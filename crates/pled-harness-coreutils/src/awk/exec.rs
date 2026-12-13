//! Statement execution.

use std::rc::Rc;

use super::ast::{Expr, Redirect, Stmt};
use super::format::sprintf;
use super::interp::{Flow, Interp, RResult, Stop};
use super::value::Value;

impl Interp<'_> {
    pub fn exec_block(&mut self, stmts: &[Stmt]) -> RResult<Flow> {
        for stmt in stmts {
            match self.exec(stmt)? {
                Flow::Normal => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::Normal)
    }

    fn exec(&mut self, stmt: &Stmt) -> RResult<Flow> {
        self.tick()?;
        match stmt {
            Stmt::Expr(e) => {
                self.eval(e)?;
            }
            Stmt::Print(args, redirect) => self.exec_print(args, redirect.as_ref())?,
            Stmt::Printf(args, redirect) => self.exec_printf(args, redirect.as_ref())?,
            Stmt::If(cond, then, otherwise) => {
                if self.eval(cond)?.to_bool() {
                    return self.exec(then);
                } else if let Some(otherwise) = otherwise {
                    return self.exec(otherwise);
                }
            }
            Stmt::While(cond, body) => {
                while self.eval(cond)?.to_bool() {
                    match self.exec(body)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        Flow::Normal | Flow::Continue => {}
                    }
                }
            }
            Stmt::Do(body, cond) => loop {
                match self.exec(body)? {
                    Flow::Break => break,
                    Flow::Return(v) => return Ok(Flow::Return(v)),
                    Flow::Normal | Flow::Continue => {}
                }
                if !self.eval(cond)?.to_bool() {
                    break;
                }
            },
            Stmt::For(init, cond, step, body) => {
                if let Some(init) = init {
                    self.exec(init)?;
                }
                loop {
                    if let Some(cond) = cond
                        && !self.eval(cond)?.to_bool()
                    {
                        break;
                    }
                    match self.exec(body)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        Flow::Normal | Flow::Continue => {}
                    }
                    if let Some(step) = step {
                        self.exec(step)?;
                    }
                }
            }
            Stmt::ForIn(key, array, body) => {
                let keys = self.array(*array)?.borrow().keys();
                for k in keys {
                    self.set_var(*key, Value::from_input(k))?;
                    match self.exec(body)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        Flow::Normal | Flow::Continue => {}
                    }
                }
            }
            Stmt::Block(stmts) => return self.exec_block(stmts),
            Stmt::Next => return Err(Stop::Next),
            Stmt::NextFile => return Err(Stop::NextFile),
            Stmt::Exit(code) => {
                if let Some(code) = code {
                    self.exit_code = self.eval(code)?.to_num() as i32;
                }
                return Err(Stop::Exit);
            }
            Stmt::Return(value) => {
                let v = match value {
                    Some(e) => self.eval(e)?,
                    None => Value::Uninit,
                };
                return Ok(Flow::Return(v));
            }
            Stmt::Break => return Ok(Flow::Break),
            Stmt::Continue => return Ok(Flow::Continue),
            Stmt::Delete(array, subs) => {
                let array = self.array(*array)?;
                match subs {
                    Some(subs) => {
                        let key = self.subscript(subs)?;
                        array.borrow_mut().remove(&key);
                    }
                    None => array.borrow_mut().clear(),
                }
            }
        }
        Ok(Flow::Normal)
    }

    fn exec_print(&mut self, args: &[Expr], redirect: Option<&Redirect>) -> RResult<()> {
        let mut line = if args.is_empty() {
            self.rec.text(&self.cfg).to_string()
        } else {
            let mut parts: Vec<Rc<str>> = Vec::with_capacity(args.len());
            for arg in args {
                let v = self.eval(arg)?;
                parts.push(self.out_s(&v));
            }
            let parts: Vec<&str> = parts.iter().map(|p| &**p).collect();
            parts.join(&self.cfg.ofs)
        };
        line.push_str(&self.cfg.ors);
        self.emit(redirect, &line)
    }

    fn exec_printf(&mut self, args: &[Expr], redirect: Option<&Redirect>) -> RResult<()> {
        let text = self.format_args(args)?;
        self.emit(redirect, &text)
    }

    /// `sprintf(args[0], args[1..])`.
    pub fn format_args(&mut self, args: &[Expr]) -> RResult<String> {
        let mut values = Vec::with_capacity(args.len());
        for arg in args {
            values.push(self.eval(arg)?);
        }
        let Some((fmt, rest)) = values.split_first() else {
            return Err(Stop::Error("printf: no format".into()));
        };
        let fmt = self.to_s(fmt);
        Ok(sprintf(&fmt, rest, &self.cfg.convfmt)?)
    }
}
