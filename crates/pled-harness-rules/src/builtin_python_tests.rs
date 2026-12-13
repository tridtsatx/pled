//! Tables for the built-in `python` pack.

use crate::builtin_tests::{check_excluded, check_table};

const TEST_PATHS: &[&str] = &[
    "tests/test_api.py",
    "pkg/test_api.py",
    "pkg/api_test.py",
    "conftest.py",
];

#[test]
fn py_no_bare_except() {
    check_table(
        "py-no-bare-except",
        "pkg/a.py",
        &["except:", "    except:  # whatever", "except : pass"],
        &[
            "except Exception:",
            "except (ValueError, KeyError):",
            "# except:",
            "s = \"except:\"",
            "'''\nexcept:\n'''",
            "except_count = 1",
        ],
    );
}

#[test]
fn py_no_swallowed_exception() {
    check_table(
        "py-no-swallowed-exception",
        "pkg/a.py",
        &[
            "try:\n    f()\nexcept Exception:\n    pass\n",
            "except Exception as e:\n    pass",
            "except BaseException: pass",
            "    except (Exception):\n        ...",
        ],
        &[
            "except Exception:\n    log.exception('x')\n",
            "except Exception:  # best effort cleanup\n    pass",
            "except Exception:\n    pass  # cache is optional",
            "except ValueError:\n    pass",
            "except FileNotFoundError:\n    continue",
            "except Exception:\n    raise",
            "except Exception:\n\n    pass",
            "# except Exception: pass",
        ],
    );
}

#[test]
fn py_no_mutable_default() {
    check_table(
        "py-no-mutable-default",
        "pkg/a.py",
        &[
            "def f(x=[]):",
            "def f(a, b={}):",
            "async def f(items: list[str] = [], n=1):",
            "def f(s=set()):",
            "def f[T](xs: list[T] = []) -> None:",
            "    items: list[str] = [],",
            "    opts: dict = {})",
        ],
        &[
            "def f(x=None):",
            "def f(x=()):",
            "def f(x=frozenset()):",
            "f(items=[], n=1)",
            "    items=[],",
            "x: list[int] = []",
            "tags: list[str] = []",
            "def f(x=field(default_factory=list)):",
            "# def f(x=[]):",
            "def f(s=\"[]\"):",
        ],
    );
}

#[test]
fn py_no_breakpoint() {
    check_table(
        "py-no-breakpoint",
        "pkg/a.py",
        &[
            "breakpoint()",
            "    import pdb; pdb.set_trace()",
            "ipdb.set_trace()",
            "from pdb import set_trace",
        ],
        &[
            "# breakpoint()",
            "s = 'pdb.set_trace()'",
            "set_breakpoint(x)",
            "import pdbx",
            "import pdb",
            "pdb.post_mortem(tb)",
        ],
    );
}

#[test]
fn py_no_bare_type_ignore() {
    check_table(
        "py-no-bare-type-ignore",
        "pkg/a.py",
        &[
            "x = f()  # type: ignore",
            "x = f()  # type: ignore  # upstream",
            "x = f()  #type:ignore",
        ],
        &[
            "x = f()  # type: ignore[attr-defined]",
            "x = f()  # type: ignore[no-untyped-call]  # upstream",
            "x: int = 1  # type: int",
            "# type: ignore",
            "  # type: ignore",
        ],
    );
}

#[test]
fn py_no_bare_noqa() {
    check_table(
        "py-no-bare-noqa",
        "pkg/a.py",
        &[
            "import x  # noqa",
            "import x  # NOQA",
            "import x  # noqa E501",
        ],
        &[
            "import x  # noqa: F401",
            "import x  # noqa:F401,E402",
            "import x  # noqa: F401  # re-export",
        ],
    );
}

#[test]
fn py_no_star_import() {
    check_table(
        "py-no-star-import",
        "pkg/a.py",
        &["from os.path import *", "  from .models import *"],
        &[
            "from os.path import join",
            "import os",
            "# from x import *",
            "from x import (a, b)",
        ],
    );
    check_excluded(
        "py-no-star-import",
        "from .models import *",
        &["pkg/__init__.py"],
    );
}

#[test]
fn py_no_eval() {
    check_table(
        "py-no-eval",
        "pkg/a.py",
        &[
            "x = eval(s)",
            "eval(code)",
            "exec(src, ns)",
            "return eval(expr)",
            "print(eval(x))",
        ],
        &[
            "model.eval()",
            "self.eval(x)",
            "def eval(self, expr):",
            "x = ast.literal_eval(s)",
            "# eval(x)",
            "s = 'eval(x)'",
            "evaluate(x)",
        ],
    );
    check_excluded("py-no-eval", "x = eval(s)", TEST_PATHS);
}

#[test]
fn py_no_shell() {
    check_table(
        "py-no-shell",
        "pkg/a.py",
        &[
            "os.system('ls')",
            "subprocess.run(cmd, shell=True)",
            "out = os.popen(cmd).read()",
        ],
        &[
            "subprocess.run(['ls', '-l'], check=True)",
            "subprocess.run(cmd, shell=False)",
            "# os.system('x')",
            "s = 'shell=True'",
        ],
    );
    check_excluded("py-no-shell", "os.system('ls')", TEST_PATHS);
}

#[test]
fn py_no_is_literal() {
    check_table(
        "py-no-is-literal",
        "pkg/a.py",
        &[
            "if x is 'a':",
            "if n is 0:",
            "if s is not \"\":",
            "if n is -1:",
            "if s is f'{x}':",
        ],
        &[
            "if x is None:",
            "if flag is True:",
            "if x is not SENTINEL:",
            "if x == 'a':",
            "# x is 'a'",
            "s = \"this is 1\"",
            "if x is MISSING:",
        ],
    );
}

#[test]
fn py_none_comparison() {
    check_table(
        "py-none-comparison",
        "pkg/a.py",
        &["if x == None:", "if x != None:", "if None == x:"],
        &[
            "if x is None:",
            "if x is not None:",
            "x = None",
            "# x == None",
            "s = 'x == None'",
            "if x == NoneType:",
        ],
    );
}

#[test]
fn py_type_comparison() {
    check_table(
        "py-type-comparison",
        "pkg/a.py",
        &[
            "if type(x) == int:",
            "if type(a) != type(b):",
            "if dict == type(x):",
        ],
        &[
            "if isinstance(x, int):",
            "if type(x) is int:",
            "t = type(x)",
            "# type(x) == int",
        ],
    );
}

#[test]
fn py_no_utcnow() {
    check_table(
        "py-no-utcnow",
        "pkg/a.py",
        &[
            "now = datetime.utcnow()",
            "dt = datetime.datetime.utcfromtimestamp(ts)",
        ],
        &[
            "now = datetime.now(timezone.utc)",
            "now = arrow.utcnow()",
            "# datetime.utcnow()",
        ],
    );
}

#[test]
fn py_prefer_builtin_generics() {
    check_table(
        "py-prefer-builtin-generics",
        "pkg/a.py",
        &[
            "from typing import List, Optional",
            "from typing import Dict",
            "def f(x: typing.Tuple[int, int]): ...",
        ],
        &[
            "from typing import Optional, TypeVar, TYPE_CHECKING",
            "from typing import Any",
            "x: list[int] = []",
            "# from typing import List",
            "from mylib.typing import List",
        ],
    );
}

#[test]
fn py_open_with_context() {
    check_table(
        "py-open-with-context",
        "pkg/a.py",
        &["f = open(path)", "    fh = open(p, 'w', encoding='utf-8')"],
        &[
            "with open(path) as f:",
            "self.fh = open(path)",
            "return open(path)",
            "data = opener(path)",
            "# f = open(path)",
        ],
    );
    check_excluded("py-open-with-context", "f = open(path)", TEST_PATHS);
}

#[test]
fn py_no_raise_generic() {
    check_table(
        "py-no-raise-generic",
        "pkg/a.py",
        &["raise Exception('bad')", "    raise BaseException(msg)"],
        &[
            "raise ValueError('bad')",
            "raise",
            "raise MyException('x')",
            "raise ExceptionGroup('x', errs)",
            "# raise Exception('x')",
        ],
    );
    check_excluded("py-no-raise-generic", "raise Exception('x')", TEST_PATHS);
}
