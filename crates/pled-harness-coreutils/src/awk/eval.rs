//! Expression evaluation.

use std::cmp::Ordering;
use std::rc::Rc;

use regex::Regex;

use super::ast::{BinOp, CmpOp, Expr, SPECIALS, UnOp, Var};
use super::interp::{Cell, Flow, Interp, MAX_CALL_DEPTH, MAX_STRING, RResult, Stop};
use super::value::{ArrRef, Value, compare};

/// Deepest expression nesting evaluated.
const MAX_EVAL_DEPTH: usize = 4000;

/// A resolved assignable location.
enum Place {
    Var(Var),
    Field(usize),
    Elem(ArrRef, Rc<str>),
}

fn arith(op: BinOp, l: f64, r: f64) -> RResult<f64> {
    Ok(match op {
        BinOp::Add => l + r,
        BinOp::Sub => l - r,
        BinOp::Mul => l * r,
        BinOp::Div if r == 0.0 => return Err(Stop::Error("division by zero".into())),
        BinOp::Div => l / r,
        BinOp::Mod if r == 0.0 => return Err(Stop::Error("division by zero in %".into())),
        BinOp::Mod => l % r,
        BinOp::Pow => l.powf(r),
    })
}

impl Interp<'_> {
    pub fn eval(&mut self, expr: &Expr) -> RResult<Value> {
        self.tick()?;
        self.depth += 1;
        let result = if self.depth > MAX_EVAL_DEPTH {
            Err(Stop::Error("expression nested too deeply".into()))
        } else {
            self.eval_inner(expr)
        };
        self.depth -= 1;
        result
    }

    fn eval_inner(&mut self, expr: &Expr) -> RResult<Value> {
        match expr {
            Expr::Num(n) => Ok(Value::Num(*n)),
            Expr::Str(s) => Ok(Value::Str(s.clone())),
            Expr::Regex(re) => {
                let text = self.rec.text(&self.cfg);
                Ok(Value::bool(re.is_match(&text)))
            }
            Expr::Var(v) => self.get_var(*v),
            Expr::Field(_) | Expr::Index(..) => {
                let place = self.place(expr)?;
                self.get_place(&place)
            }
            Expr::Assign(lhs, op, rhs) => {
                let place = self.place(lhs)?;
                let value = match op {
                    None => self.eval(rhs)?,
                    Some(op) => {
                        let current = self.get_place(&place)?.to_num();
                        let operand = self.eval(rhs)?.to_num();
                        Value::Num(arith(*op, current, operand)?)
                    }
                };
                self.set_place(&place, value.clone())?;
                Ok(value)
            }
            Expr::Cond(c, a, b) => {
                if self.eval(c)?.to_bool() {
                    self.eval(a)
                } else {
                    self.eval(b)
                }
            }
            Expr::And(a, b) => Ok(Value::bool(
                self.eval(a)?.to_bool() && self.eval(b)?.to_bool(),
            )),
            Expr::Or(a, b) => Ok(Value::bool(
                self.eval(a)?.to_bool() || self.eval(b)?.to_bool(),
            )),
            Expr::Binary(op, a, b) => {
                let l = self.eval(a)?.to_num();
                let r = self.eval(b)?.to_num();
                Ok(Value::Num(arith(*op, l, r)?))
            }
            Expr::Cmp(op, a, b) => {
                let l = self.eval(a)?;
                let r = self.eval(b)?;
                let ord = compare(&l, &r, &self.cfg.convfmt);
                Ok(Value::bool(match (op, ord) {
                    (CmpOp::Ne, None) => true,
                    (_, None) => false,
                    (CmpOp::Lt, Some(o)) => o == Ordering::Less,
                    (CmpOp::Le, Some(o)) => o != Ordering::Greater,
                    (CmpOp::Eq, Some(o)) => o == Ordering::Equal,
                    (CmpOp::Ne, Some(o)) => o != Ordering::Equal,
                    (CmpOp::Gt, Some(o)) => o == Ordering::Greater,
                    (CmpOp::Ge, Some(o)) => o != Ordering::Less,
                }))
            }
            Expr::Match(negated, text, pattern) => {
                let text = self.eval(text)?;
                let text = self.to_s(&text);
                let re = self.regex_of(pattern)?;
                Ok(Value::bool(re.is_match(&text) != *negated))
            }
            Expr::Concat(a, b) => {
                let l = self.eval(a)?;
                let l = self.to_s(&l);
                let r = self.eval(b)?;
                let r = self.to_s(&r);
                if l.len() + r.len() > MAX_STRING {
                    return Err(Stop::Error(format!(
                        "string longer than {MAX_STRING} bytes"
                    )));
                }
                let mut joined = String::with_capacity(l.len() + r.len());
                joined.push_str(&l);
                joined.push_str(&r);
                Ok(Value::Str(Rc::from(joined)))
            }
            Expr::In(subs, array) => {
                let key = self.subscript(subs)?;
                let array = self.array(*array)?;
                let found = array.borrow().contains(&key);
                Ok(Value::bool(found))
            }
            Expr::Unary(op, operand) => {
                let v = self.eval(operand)?;
                Ok(match op {
                    UnOp::Neg => Value::Num(-v.to_num()),
                    UnOp::Plus => Value::Num(v.to_num()),
                    UnOp::Not => Value::bool(!v.to_bool()),
                })
            }
            Expr::IncDec {
                target,
                delta,
                prefix,
            } => {
                let place = self.place(target)?;
                let old = self.get_place(&place)?.to_num();
                let new = old + delta;
                self.set_place(&place, Value::Num(new))?;
                Ok(Value::Num(if *prefix { new } else { old }))
            }
            Expr::Call(index, args) => self.call_user(*index, args),
            Expr::Builtin(b, args) => self.call_builtin(*b, args),
            Expr::Getline(source, target) => self.eval_getline(source, target.as_deref()),
        }
    }

    /// The regular expression an operand stands for: a literal, or a string used as one.
    pub fn regex_of(&mut self, expr: &Expr) -> RResult<Rc<Regex>> {
        if let Expr::Regex(re) = expr {
            return Ok(re.clone());
        }
        let v = self.eval(expr)?;
        let source = self.to_s(&v);
        Ok(self.rx.get(&source)?)
    }

    pub fn subscript(&mut self, subs: &[Expr]) -> RResult<Rc<str>> {
        let mut parts = Vec::with_capacity(subs.len());
        for sub in subs {
            let v = self.eval(sub)?;
            parts.push(self.to_s(&v));
        }
        Ok(match parts.as_slice() {
            [one] => one.clone(),
            _ => {
                let joined: Vec<&str> = parts.iter().map(|p| &**p).collect();
                Rc::from(joined.join(&self.cfg.subsep))
            }
        })
    }

    fn place(&mut self, expr: &Expr) -> RResult<Place> {
        match expr {
            Expr::Var(v) => Ok(Place::Var(*v)),
            Expr::Field(index) => {
                let n = self.eval(index)?.to_num();
                if n < 0.0 || n.is_nan() {
                    return Err(Stop::Error(format!("attempt to access field {n}")));
                }
                Ok(Place::Field(n as usize))
            }
            Expr::Index(var, subs) => {
                let key = self.subscript(subs)?;
                Ok(Place::Elem(self.array(*var)?, key))
            }
            _ => Err(Stop::Error("assignment to a non-variable".into())),
        }
    }

    fn get_place(&mut self, place: &Place) -> RResult<Value> {
        match place {
            Place::Var(v) => self.get_var(*v),
            Place::Field(i) => Ok(self.rec.field(*i, &self.cfg, &mut self.rx)?),
            Place::Elem(array, key) => match array.borrow_mut().entry(key) {
                Some(v) => Ok(v.clone()),
                None => Err(Stop::Error("array too large".into())),
            },
        }
    }

    fn set_place(&mut self, place: &Place, value: Value) -> RResult<()> {
        match place {
            Place::Var(v) => self.set_var(*v, value),
            Place::Field(i) => {
                let text = self.to_s(&value);
                Ok(self.rec.set_field(*i, text, &self.cfg, &mut self.rx)?)
            }
            Place::Elem(array, key) => match array.borrow_mut().entry(key) {
                Some(slot) => {
                    *slot = value;
                    Ok(())
                }
                None => Err(Stop::Error("array too large".into())),
            },
        }
    }

    /// Assign to an lvalue expression (`getline var`, `sub()` targets).
    pub fn assign_to(&mut self, target: &Expr, value: Value) -> RResult<()> {
        let place = self.place(target)?;
        self.set_place(&place, value)
    }

    fn cell_of(&self, var: Var) -> Option<&Cell> {
        match var {
            Var::Global(slot) => self.globals.get(slot),
            Var::Local(i) => self.frames.last().and_then(|f| f.get(i)),
        }
    }

    fn call_user(&mut self, index: usize, args: &[Expr]) -> RResult<Value> {
        let prog = self.prog;
        let func = &prog.funcs[index];
        if args.len() > func.nparams {
            return Err(Stop::Error(format!(
                "function {} called with {} arguments, accepts only {}",
                func.name,
                args.len(),
                func.nparams
            )));
        }
        if self.frames.len() >= MAX_CALL_DEPTH {
            return Err(Stop::Error(format!(
                "function calls nested more than {MAX_CALL_DEPTH} deep"
            )));
        }
        let mut cells = Vec::with_capacity(func.nparams);
        // Untyped variables passed down may become arrays in the callee; bind them back.
        let mut maybe_arrays = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            let cell = match arg {
                Expr::Var(v) if !matches!(v, Var::Global(s) if *s < SPECIALS.len()) => {
                    match self.cell_of(*v) {
                        Some(Cell::Arr(a)) => Cell::Arr(a.clone()),
                        Some(Cell::Val(Value::Uninit)) => {
                            maybe_arrays.push((i, *v));
                            Cell::Val(Value::Uninit)
                        }
                        Some(Cell::Val(_)) | None => Cell::Val(self.get_var(*v)?),
                    }
                }
                other => Cell::Val(self.eval(other)?),
            };
            cells.push(cell);
        }
        while cells.len() < func.nparams {
            cells.push(Cell::Val(Value::Uninit));
        }
        self.frames.push(cells);
        let outcome = self.exec_block(&func.body);
        let frame = self.frames.pop().unwrap_or_default();
        for (i, var) in maybe_arrays {
            if let Some(Cell::Arr(a)) = frame.get(i) {
                self.bind_array(var, a.clone());
            }
        }
        match outcome? {
            Flow::Return(v) => Ok(v),
            Flow::Normal | Flow::Break | Flow::Continue => Ok(Value::Uninit),
        }
    }

    fn bind_array(&mut self, var: Var, array: ArrRef) {
        let cell = match var {
            Var::Global(slot) => self.globals.get_mut(slot),
            Var::Local(i) => self.frames.last_mut().and_then(|f| f.get_mut(i)),
        };
        if let Some(cell @ Cell::Val(Value::Uninit)) = cell {
            *cell = Cell::Arr(array);
        }
    }
}
