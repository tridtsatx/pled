//! Interpreter state, variables and the `BEGIN` / record / `END` driver.

use std::cell::RefCell;
use std::rc::Rc;

use super::ast::{
    ARGC, ARGV, CONVFMT, ENVIRON, FILENAME, FNR, FS, NF, NR, OFMT, OFS, ORS, Pattern, Program,
    RLENGTH, RS, RSTART, SPECIALS, SUBSEP, Var,
};
use super::io::Io;
use super::record::Record;
use super::regex::RegexCache;
use super::value::{ArrRef, Array, Value};

/// Expression evaluations one run may perform; guards against endless loops.
pub(super) const MAX_STEPS: u64 = 1 << 30;
/// Deepest user function call nesting.
pub(super) const MAX_CALL_DEPTH: usize = 400;
/// Longest string a program may build.
pub(super) const MAX_STRING: usize = crate::MAX_INPUT_BYTES as usize;

/// Why evaluation stopped early.
pub(super) enum Stop {
    Error(String),
    Exit,
    Next,
    NextFile,
}

impl From<String> for Stop {
    fn from(message: String) -> Self {
        Stop::Error(message)
    }
}

pub(super) type RResult<T> = Result<T, Stop>;

pub(super) enum Cell {
    Val(Value),
    Arr(ArrRef),
}

pub(super) enum Flow {
    Normal,
    Break,
    Continue,
    Return(Value),
}

/// Cached string values of the variables the interpreter consults constantly.
pub(super) struct Config {
    pub fs: Rc<str>,
    pub ofs: Rc<str>,
    pub ors: Rc<str>,
    pub rs: Rc<str>,
    pub subsep: Rc<str>,
    pub convfmt: Rc<str>,
    pub ofmt: Rc<str>,
}

pub(super) struct Interp<'p> {
    pub prog: &'p Program,
    pub globals: Vec<Cell>,
    pub frames: Vec<Vec<Cell>>,
    pub cfg: Config,
    pub rec: Record,
    pub io: Io,
    pub rx: RegexCache,
    pub nr: f64,
    pub fnr: f64,
    pub steps: u64,
    pub depth: usize,
    pub max_steps: u64,
    pub range_active: Vec<bool>,
    pub exit_code: i32,
    pub rng_state: u64,
    pub seed: f64,
}

impl<'p> Interp<'p> {
    pub fn new(prog: &'p Program, io: Io) -> Self {
        let rc = |s: &str| Rc::<str>::from(s);
        let mut globals: Vec<Cell> = (0..prog.globals.len())
            .map(|_| Cell::Val(Value::Uninit))
            .collect();
        let defaults: [(usize, &str); 7] = [
            (FS, " "),
            (OFS, " "),
            (ORS, "\n"),
            (RS, "\n"),
            (SUBSEP, "\x1c"),
            (CONVFMT, "%.6g"),
            (OFMT, "%.6g"),
        ];
        for (slot, text) in defaults {
            globals[slot] = Cell::Val(Value::str(text));
        }
        globals[ENVIRON] = Cell::Arr(Rc::new(RefCell::new(Array::default())));
        globals[ARGV] = Cell::Arr(Rc::new(RefCell::new(Array::default())));
        globals[RSTART] = Cell::Val(Value::Num(0.0));
        globals[RLENGTH] = Cell::Val(Value::Num(-1.0));
        Self {
            prog,
            globals,
            frames: Vec::new(),
            cfg: Config {
                fs: rc(" "),
                ofs: rc(" "),
                ors: rc("\n"),
                rs: rc("\n"),
                subsep: rc("\x1c"),
                convfmt: rc("%.6g"),
                ofmt: rc("%.6g"),
            },
            rec: Record::new(rc(" ")),
            io,
            rx: RegexCache::default(),
            nr: 0.0,
            fnr: 0.0,
            steps: 0,
            depth: 0,
            max_steps: MAX_STEPS,
            range_active: vec![false; prog.rules.len()],
            exit_code: 0,
            rng_state: 0,
            seed: 0.0,
        }
    }

    /// Slot of a global by name, if the program (or a predefined variable) uses it.
    pub fn global_slot(&self, name: &str) -> Option<usize> {
        self.prog.globals.iter().position(|g| g == name)
    }

    // ---- variables ----

    pub fn get_var(&mut self, var: Var) -> RResult<Value> {
        match var {
            Var::Global(NF) => Ok(Value::Num(self.rec.nf(&mut self.rx)? as f64)),
            Var::Global(NR) => Ok(Value::Num(self.nr)),
            Var::Global(FNR) => Ok(Value::Num(self.fnr)),
            Var::Global(slot) => self.cell_value(&self.globals[slot], slot),
            Var::Local(i) => match self.frames.last().map(|f| &f[i]) {
                Some(Cell::Val(v)) => Ok(v.clone()),
                Some(Cell::Arr(_)) => {
                    Err(Stop::Error("can't use an array in scalar context".into()))
                }
                None => Ok(Value::Uninit),
            },
        }
    }

    fn cell_value(&self, cell: &Cell, slot: usize) -> RResult<Value> {
        match cell {
            Cell::Val(v) => Ok(v.clone()),
            Cell::Arr(_) => Err(Stop::Error(format!(
                "can't use array {} in scalar context",
                self.prog.globals.get(slot).map_or("?", String::as_str)
            ))),
        }
    }

    pub fn set_var(&mut self, var: Var, value: Value) -> RResult<()> {
        match var {
            Var::Global(slot) => {
                if slot < SPECIALS.len() {
                    self.set_special(slot, &value)?;
                }
                match &self.globals[slot] {
                    Cell::Arr(_) => Err(Stop::Error(format!(
                        "can't assign to {}; it's an array name",
                        self.prog.globals[slot]
                    ))),
                    Cell::Val(_) => {
                        self.globals[slot] = Cell::Val(value);
                        Ok(())
                    }
                }
            }
            Var::Local(i) => match self.frames.last_mut().map(|f| &mut f[i]) {
                Some(Cell::Arr(_)) => Err(Stop::Error("can't assign to an array name".into())),
                Some(cell) => {
                    *cell = Cell::Val(value);
                    Ok(())
                }
                None => Ok(()),
            },
        }
    }

    fn set_special(&mut self, slot: usize, value: &Value) -> RResult<()> {
        let text = || value.to_str(&self.cfg.convfmt);
        match slot {
            NF => self.rec.set_nf(value.to_num(), &mut self.rx)?,
            NR => self.nr = value.to_num(),
            FNR => self.fnr = value.to_num(),
            FS => self.cfg.fs = text(),
            OFS => self.cfg.ofs = text(),
            ORS => self.cfg.ors = text(),
            RS => self.cfg.rs = text(),
            SUBSEP => self.cfg.subsep = text(),
            CONVFMT => self.cfg.convfmt = text(),
            OFMT => self.cfg.ofmt = text(),
            _ => {}
        }
        Ok(())
    }

    /// The array behind `var`, turning an unused variable into an array.
    pub fn array(&mut self, var: Var) -> RResult<ArrRef> {
        let name = |i: &Interp, v: Var| match v {
            Var::Global(s) => i.prog.globals[s].clone(),
            Var::Local(_) => "parameter".to_string(),
        };
        let cell = match var {
            Var::Global(slot) => self.globals.get_mut(slot),
            Var::Local(i) => self.frames.last_mut().and_then(|f| f.get_mut(i)),
        };
        match cell {
            Some(Cell::Arr(a)) => Ok(a.clone()),
            Some(slot @ Cell::Val(Value::Uninit)) => {
                let array: ArrRef = Rc::new(RefCell::new(Array::default()));
                *slot = Cell::Arr(array.clone());
                Ok(array)
            }
            Some(Cell::Val(_)) | None => Err(Stop::Error(format!(
                "can't use scalar {} as an array",
                name(self, var)
            ))),
        }
    }

    pub fn to_s(&self, v: &Value) -> Rc<str> {
        v.to_str(&self.cfg.convfmt)
    }

    /// String form of a value for `print` (non-integers use `OFMT`).
    pub fn out_s(&self, v: &Value) -> Rc<str> {
        v.to_str(&self.cfg.ofmt)
    }

    pub fn tick(&mut self) -> RResult<()> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err(Stop::Error(
                "execution step limit exceeded (endless loop?)".into(),
            ));
        }
        Ok(())
    }

    // ---- driver ----

    /// Run the program; returns the exit status.
    pub fn run(&mut self) -> i32 {
        match self.drive() {
            Ok(()) | Err(Stop::Exit) => {}
            Err(Stop::Error(message)) => {
                self.io.stderr.push_str(&format!("awk: {message}\n"));
                self.exit_code = 2;
            }
            Err(Stop::Next | Stop::NextFile) => {}
        }
        if let Err(message) = self.io.close_all() {
            self.io.stderr.push_str(&format!("awk: {message}\n"));
            self.exit_code = 2;
        }
        // Commands have written what they had; now the output awk held back.
        match self.io.flush_stdout() {
            Ok(()) | Err(Stop::Exit | Stop::Next | Stop::NextFile) => {}
            Err(Stop::Error(message)) => {
                self.io.stderr.push_str(&format!("awk: {message}\n"));
                self.exit_code = 2;
            }
        }
        self.exit_code
    }

    fn drive(&mut self) -> RResult<()> {
        let prog = self.prog;
        let mut exiting = false;
        for action in &prog.begin {
            match self.exec_block(action) {
                Err(Stop::Exit) => {
                    exiting = true;
                    break;
                }
                Err(Stop::Next | Stop::NextFile) => {
                    return Err(Stop::Error("`next` used in BEGIN".into()));
                }
                Err(e) => return Err(e),
                Ok(_) => {}
            }
        }
        if !exiting && (!prog.rules.is_empty() || !prog.end.is_empty()) {
            self.main_loop()?;
        }
        for action in &prog.end {
            match self.exec_block(action) {
                Err(Stop::Exit) => break,
                Err(Stop::Next | Stop::NextFile) => {
                    return Err(Stop::Error("`next` used in END".into()));
                }
                Err(e) => return Err(e),
                Ok(_) => {}
            }
        }
        Ok(())
    }

    /// Read records and run the rules until the input ends or `exit` runs.
    fn main_loop(&mut self) -> RResult<()> {
        let prog = self.prog;
        while let Some(text) = self.next_main_record()? {
            self.rec.set(Rc::from(text), &self.cfg);
            for (index, rule) in prog.rules.iter().enumerate() {
                self.tick()?;
                if !self.rule_matches(index, &rule.pattern)? {
                    continue;
                }
                let outcome = match &rule.action {
                    Some(action) => self.exec_block(action).map(|_| ()),
                    None => self.print_record(),
                };
                match outcome {
                    Ok(()) => {}
                    Err(Stop::Next) => break,
                    Err(Stop::NextFile) => {
                        self.io.skip_file();
                        break;
                    }
                    Err(Stop::Exit) => return Ok(()),
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }

    fn rule_matches(&mut self, index: usize, pattern: &Pattern) -> RResult<bool> {
        match pattern {
            Pattern::Always => Ok(true),
            Pattern::Expr(e) => Ok(self.eval(e)?.to_bool()),
            Pattern::Range(start, end) => {
                if !self.range_active[index] {
                    if !self.eval(start)?.to_bool() {
                        return Ok(false);
                    }
                    self.range_active[index] = true;
                }
                if self.eval(end)?.to_bool() {
                    self.range_active[index] = false;
                }
                Ok(true)
            }
        }
    }

    fn print_record(&mut self) -> RResult<()> {
        let text = self.rec.text(&self.cfg);
        let mut line = text.to_string();
        line.push_str(&self.cfg.ors);
        self.io.write_stdout(&line)?;
        Ok(())
    }

    pub fn fill_filename(&mut self, name: &str) {
        self.globals[FILENAME] = Cell::Val(Value::str(name));
    }

    pub fn arg_count(&self) -> usize {
        match &self.globals[ARGC] {
            Cell::Val(v) => v.to_num().max(0.0) as usize,
            Cell::Arr(_) => 0,
        }
    }
}
