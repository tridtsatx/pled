//! Memoized cell/range evaluator with cycle detection and bounded evaluation budget.

use std::collections::{HashMap, HashSet};

use crate::ast::{WorkbookCell, Worksheet};

use super::fns::{
    eval_binary, eval_eager_fn, finite_or_num_err, matches_criteria, to_bool, to_number,
};
use super::{
    CellCoord, CellRef, EvaluatedWorkbook, Expr, FormulaError, FormulaValue, MAX_EVAL_DEPTH,
    MAX_EVAL_STEPS, MAX_RANGE_CELLS, UnaryOp, parse_formula,
};

pub(crate) enum ArgVal {
    Single(FormulaValue),
    Range(Vec<FormulaValue>),
}

struct Evaluator<'a> {
    worksheets: &'a [Worksheet],
    sheet_indices: HashMap<String, usize>,
    cache: EvaluatedWorkbook,
    visiting: HashSet<CellCoord>,
    steps: usize,
}

pub(crate) fn evaluate_all(worksheets: &[Worksheet]) -> EvaluatedWorkbook {
    let mut sheet_indices = HashMap::with_capacity(worksheets.len());
    for (idx, sheet) in worksheets.iter().enumerate() {
        sheet_indices.insert(sheet.name.to_lowercase(), idx);
    }
    let mut ev = Evaluator {
        worksheets,
        sheet_indices,
        cache: HashMap::new(),
        visiting: HashSet::new(),
        steps: 0,
    };
    let mut out = HashMap::new();
    for (s, sheet) in worksheets.iter().enumerate() {
        for (r, row) in sheet.rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if cell.kind == "formula" {
                    let (val, _) = ev.eval_cell((s, r, c), 0);
                    out.insert((s, r, c), val);
                }
            }
        }
    }
    out
}

impl<'a> Evaluator<'a> {
    fn tick(&mut self) -> Result<(), FormulaError> {
        self.steps += 1;
        if self.steps > MAX_EVAL_STEPS {
            return Err(FormulaError::Cycle);
        }
        Ok(())
    }

    fn resolve_sheet(&self, current: usize, name: Option<&str>) -> Option<usize> {
        match name {
            None => Some(current),
            Some(n) => self.sheet_indices.get(&n.to_lowercase()).copied(),
        }
    }

    fn cell_at(&self, (s, r, c): CellCoord) -> Option<&'a WorkbookCell> {
        self.worksheets
            .get(s)
            .and_then(|sh| sh.rows.get(r))
            .and_then(|row| row.get(c))
    }

    fn eval_cell(&mut self, coord: CellCoord, depth: usize) -> (FormulaValue, bool) {
        if self.tick().is_err() || depth > MAX_EVAL_DEPTH || self.visiting.contains(&coord) {
            return (FormulaValue::Error(FormulaError::Cycle), true);
        }
        if let Some(cached) = self.cache.get(&coord) {
            return (cached.clone(), false);
        }
        let Some(cell) = self.cell_at(coord) else {
            return (FormulaValue::Empty, false);
        };
        if cell.kind != "formula" {
            return (literal_value(cell), false);
        }
        self.visiting.insert(coord);
        let (val, hit_cycle) = match parse_formula(&cell.value) {
            Ok(expr) => self.eval_expr(&expr, coord.0, depth + 1),
            Err(e) => (FormulaValue::Error(e), false),
        };
        self.visiting.remove(&coord);
        if !hit_cycle {
            self.cache.insert(coord, val.clone());
        }
        (val, hit_cycle)
    }

    fn resolve_range(
        &self,
        current_sheet: usize,
        start: &CellRef,
        end: &CellRef,
    ) -> Result<(usize, usize, usize, usize, usize), FormulaError> {
        let s_idx = self
            .resolve_sheet(current_sheet, start.sheet.as_deref())
            .ok_or(FormulaError::Ref)?;
        let e_idx = self
            .resolve_sheet(s_idx, end.sheet.as_deref())
            .ok_or(FormulaError::Ref)?;
        if s_idx != e_idx {
            return Err(FormulaError::Ref);
        }
        let r1 = start.row.min(end.row);
        let r2 = start.row.max(end.row);
        let c1 = start.col.min(end.col);
        let c2 = start.col.max(end.col);
        let count = (r2 - r1 + 1).saturating_mul(c2 - c1 + 1);
        if count > MAX_RANGE_CELLS {
            return Err(FormulaError::Value);
        }
        Ok((s_idx, r1, c1, r2, c2))
    }

    fn eval_range_values(
        &mut self,
        sheet: usize,
        r1: usize,
        c1: usize,
        r2: usize,
        c2: usize,
        depth: usize,
    ) -> (Vec<FormulaValue>, bool) {
        let mut vals = Vec::with_capacity((r2 - r1 + 1) * (c2 - c1 + 1));
        let mut hit_cycle = false;
        for r in r1..=r2 {
            for c in c1..=c2 {
                let (v, cyc) = self.eval_cell((sheet, r, c), depth);
                hit_cycle |= cyc;
                vals.push(v);
            }
        }
        (vals, hit_cycle)
    }

    fn eval_expr(&mut self, expr: &Expr, sheet: usize, depth: usize) -> (FormulaValue, bool) {
        if self.tick().is_err() || depth > MAX_EVAL_DEPTH {
            return (FormulaValue::Error(FormulaError::Cycle), true);
        }
        match expr {
            Expr::Number(n) => (FormulaValue::Number(*n), false),
            Expr::Text(s) => (FormulaValue::Text(s.clone()), false),
            Expr::Bool(b) => (FormulaValue::Bool(*b), false),
            Expr::Error(e) => (FormulaValue::Error(*e), false),
            Expr::Cell(cref) => {
                let Some(s_idx) = self.resolve_sheet(sheet, cref.sheet.as_deref()) else {
                    return (FormulaValue::Error(FormulaError::Ref), false);
                };
                self.eval_cell((s_idx, cref.row, cref.col), depth)
            }
            Expr::Range(_, _) => (FormulaValue::Error(FormulaError::Value), false),
            Expr::Unary(op, inner) => {
                let (val, cyc) = self.eval_expr(inner, sheet, depth + 1);
                let out = match to_number(&val) {
                    Ok(n) => match op {
                        UnaryOp::Plus => FormulaValue::Number(n),
                        UnaryOp::Neg => FormulaValue::Number(-n),
                        UnaryOp::Percent => FormulaValue::Number(n / 100.0),
                    },
                    Err(e) => FormulaValue::Error(e),
                };
                (out, cyc)
            }
            Expr::Binary(op, lhs, rhs) => {
                let (lv, lc) = self.eval_expr(lhs, sheet, depth + 1);
                let (rv, rc) = self.eval_expr(rhs, sheet, depth + 1);
                (eval_binary(*op, lv, rv), lc || rc)
            }
            Expr::Call(name, args) => self.eval_call(name, args, sheet, depth + 1),
        }
    }

    fn eval_arg(&mut self, expr: &Expr, sheet: usize, depth: usize) -> (ArgVal, bool) {
        if let Expr::Range(start, end) = expr {
            return match self.resolve_range(sheet, start, end) {
                Ok((s, r1, c1, r2, c2)) => {
                    let (vals, cyc) = self.eval_range_values(s, r1, c1, r2, c2, depth);
                    (ArgVal::Range(vals), cyc)
                }
                Err(e) => (ArgVal::Single(FormulaValue::Error(e)), false),
            };
        }
        let (v, cyc) = self.eval_expr(expr, sheet, depth);
        (ArgVal::Single(v), cyc)
    }

    fn eval_call(
        &mut self,
        name: &str,
        args: &[Expr],
        sheet: usize,
        depth: usize,
    ) -> (FormulaValue, bool) {
        match name {
            "IF" => self.fn_if(args, sheet, depth),
            "IFERROR" => self.fn_iferror(args, sheet, depth),
            "SUMIF" => self.fn_sumif(args, sheet, depth),
            "COUNTIF" => self.fn_countif(args, sheet, depth),
            _ => {
                let mut evaluated = Vec::with_capacity(args.len());
                let mut cyc = false;
                for arg in args {
                    let (v, c) = self.eval_arg(arg, sheet, depth);
                    cyc |= c;
                    evaluated.push(v);
                }
                (eval_eager_fn(name, &evaluated), cyc)
            }
        }
    }

    fn fn_if(&mut self, args: &[Expr], sheet: usize, depth: usize) -> (FormulaValue, bool) {
        if args.len() < 2 || args.len() > 3 {
            return (FormulaValue::Error(FormulaError::Value), false);
        }
        let (cond, cc) = self.eval_expr(&args[0], sheet, depth);
        let take_then = match to_bool(&cond) {
            Ok(b) => b,
            Err(e) => return (FormulaValue::Error(e), cc),
        };
        if take_then {
            let (v, vc) = self.eval_expr(&args[1], sheet, depth);
            (v, cc || vc)
        } else if let Some(else_expr) = args.get(2) {
            let (v, vc) = self.eval_expr(else_expr, sheet, depth);
            (v, cc || vc)
        } else {
            (FormulaValue::Bool(false), cc)
        }
    }

    fn fn_iferror(&mut self, args: &[Expr], sheet: usize, depth: usize) -> (FormulaValue, bool) {
        if args.len() != 2 {
            return (FormulaValue::Error(FormulaError::Value), false);
        }
        let (val, vc) = self.eval_expr(&args[0], sheet, depth);
        if matches!(val, FormulaValue::Error(_)) {
            let (fb, fc) = self.eval_expr(&args[1], sheet, depth);
            (fb, vc || fc)
        } else {
            (val, vc)
        }
    }

    fn fn_sumif(&mut self, args: &[Expr], sheet: usize, depth: usize) -> (FormulaValue, bool) {
        if args.len() < 2 || args.len() > 3 {
            return (FormulaValue::Error(FormulaError::Value), false);
        }
        let (rs, r1, c1, r2, c2) = match self.bounds_of(sheet, &args[0]) {
            Ok(b) => b,
            Err(e) => return (FormulaValue::Error(e), false),
        };
        let (crit, cc) = self.eval_expr(&args[1], sheet, depth);
        if let FormulaValue::Error(e) = crit {
            return (FormulaValue::Error(e), cc);
        }
        let (ss, sr1, sc1) = match args.get(2) {
            None => (rs, r1, c1),
            Some(expr) => match self.bounds_of(sheet, expr) {
                Ok((s, rr1, cc1, _, _)) => (s, rr1, cc1),
                Err(e) => return (FormulaValue::Error(e), cc),
            },
        };
        let mut sum = 0.0;
        let mut hit_cycle = cc;
        for dr in 0..=(r2 - r1) {
            for dc in 0..=(c2 - c1) {
                let (cv, c_cyc) = self.eval_cell((rs, r1 + dr, c1 + dc), depth);
                hit_cycle |= c_cyc;
                if matches_criteria(&cv, &crit) {
                    let (sv, s_cyc) = self.eval_cell((ss, sr1 + dr, sc1 + dc), depth);
                    hit_cycle |= s_cyc;
                    match sv {
                        FormulaValue::Number(n) => sum += n,
                        FormulaValue::Error(e) => return (FormulaValue::Error(e), hit_cycle),
                        _ => {}
                    }
                }
            }
        }
        (finite_or_num_err(sum), hit_cycle)
    }

    fn bounds_of(
        &self,
        sheet: usize,
        expr: &Expr,
    ) -> Result<(usize, usize, usize, usize, usize), FormulaError> {
        match expr {
            Expr::Range(a, b) => self.resolve_range(sheet, a, b),
            Expr::Cell(a) => self.resolve_range(sheet, a, a),
            _ => Err(FormulaError::Value),
        }
    }

    fn fn_countif(&mut self, args: &[Expr], sheet: usize, depth: usize) -> (FormulaValue, bool) {
        if args.len() != 2 {
            return (FormulaValue::Error(FormulaError::Value), false);
        }
        let (range_arg, rc) = self.eval_arg(&args[0], sheet, depth);
        let (crit, cc) = self.eval_expr(&args[1], sheet, depth);
        if let FormulaValue::Error(e) = crit {
            return (FormulaValue::Error(e), rc || cc);
        }
        let vals = match range_arg {
            ArgVal::Range(v) => v,
            ArgVal::Single(v) => vec![v],
        };
        let count = vals.iter().filter(|v| matches_criteria(v, &crit)).count();
        (FormulaValue::Number(count as f64), rc || cc)
    }
}

fn literal_value(cell: &WorkbookCell) -> FormulaValue {
    match cell.kind.as_str() {
        "number" => cell
            .value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map_or(
                FormulaValue::Error(FormulaError::Value),
                FormulaValue::Number,
            ),
        "boolean" => FormulaValue::Bool(cell.value == "true"),
        "string" if cell.value.is_empty() => FormulaValue::Empty,
        _ => FormulaValue::Text(cell.value.clone()),
    }
}
