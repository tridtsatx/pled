//! The long-context tasks: a retrieval of one fact (needle) and one that chains three facts
//! (multi-hop), hidden among look-alike records, with an answer a program can check.

use crate::history::{Rng, word};

#[cfg(test)]
#[path = "tasks_tests.rs"]
mod tasks_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Needle,
    MultiHop,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Needle => "needle",
            Kind::MultiHop => "multi-hop",
        }
    }
}

pub struct Task {
    pub kind: Kind,
    /// The records and the question, one user message.
    pub prompt: String,
    /// The digits a correct reply contains.
    pub answer: String,
}

pub const SYSTEM: &str = "You answer questions about a long list of records. Use only the \
records. Reply with the requested digits only, nothing else.";

/// A name no other record can share by accident: four pseudo-word syllables, capitalised.
fn name(rng: &mut Rng, avoid: &[String]) -> String {
    loop {
        let w = format!("{}{}", word(rng), word(rng));
        let name = format!("{}{}", w[..1].to_uppercase(), &w[1..]);
        if !avoid.contains(&name) {
            return name;
        }
    }
}

fn digits(rng: &mut Rng, n: usize) -> String {
    (0..n)
        .map(|_| char::from(b'0' + rng.below(10) as u8))
        .collect()
}

/// Which template a record uses.
#[derive(Clone, Copy)]
enum Shape {
    Vault,
    Supervisor,
    Workshop,
    Prefix,
}

fn record(shape: Shape, a: &str, b: &str) -> String {
    match shape {
        Shape::Vault => format!("The vault code of project {a} is {b}."),
        Shape::Supervisor => format!("The supervisor of {a} is {b}."),
        Shape::Workshop => format!("The workshop of {a} is in the city of {b}."),
        Shape::Prefix => format!("The telephone prefix of the city of {a} is {b}."),
    }
}

/// A look-alike: the template of `shape` with names and digits that answer nothing.
fn distractor(rng: &mut Rng, shape: Shape, avoid: &[String]) -> String {
    let a = name(rng, avoid);
    let b = match shape {
        Shape::Vault => digits(rng, 6),
        Shape::Prefix => digits(rng, 5),
        Shape::Supervisor | Shape::Workshop => name(rng, avoid),
    };
    record(shape, &a, &b)
}

/// Records of `target_chars` characters (numbered, one per line) with `facts` placed at
/// fractions of the list (`depth` in 0..1), each fact a full record.
fn haystack(
    rng: &mut Rng,
    target_chars: usize,
    facts: &[(f32, String)],
    avoid: &[String],
    shapes: &[Shape],
) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut len = 0;
    while len < target_chars || lines.len() <= facts.len() {
        let shape = shapes[rng.below(shapes.len() as u64) as usize];
        let line = distractor(rng, shape, avoid);
        // The number in front and the newline behind count too.
        len += line.len() + format!("[{}] ", lines.len()).len() + 1;
        lines.push(line);
    }
    let mut sorted: Vec<&(f32, String)> = facts.iter().collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut floor = 0;
    for (depth, fact) in sorted {
        // Each fact lands strictly after the previous one, so none overwrites another.
        let at = (((lines.len() as f32) * depth) as usize).clamp(floor, lines.len() - 1);
        lines[at] = fact.clone();
        floor = at + 1;
    }
    let mut out = String::with_capacity(len);
    for (i, line) in lines.iter().enumerate() {
        out.push_str(&format!("[{i}] {line}\n"));
    }
    out
}

/// A depth in `0.05..0.95`, spread by the rng.
fn depth(rng: &mut Rng) -> f32 {
    0.05 + 0.9 * (rng.below(10_000) as f32 / 10_000.0)
}

pub fn build(kind: Kind, seed: u64, target_chars: usize) -> Task {
    let mut rng = Rng::new(seed ^ 0x51F7);
    match kind {
        Kind::Needle => {
            let project = name(&mut rng, &[]);
            let code = digits(&mut rng, 6);
            let facts = [(depth(&mut rng), record(Shape::Vault, &project, &code))];
            let body = haystack(
                &mut rng,
                target_chars,
                &facts,
                std::slice::from_ref(&project),
                &[Shape::Vault, Shape::Supervisor],
            );
            Task {
                kind,
                prompt: format!("{body}\nWhat is the vault code of project {project}?"),
                answer: code,
            }
        }
        Kind::MultiHop => {
            let person = name(&mut rng, &[]);
            let boss = name(&mut rng, std::slice::from_ref(&person));
            let city = name(&mut rng, &[person.clone(), boss.clone()]);
            let prefix = digits(&mut rng, 5);
            let facts = [
                (depth(&mut rng), record(Shape::Supervisor, &person, &boss)),
                (depth(&mut rng), record(Shape::Workshop, &boss, &city)),
                (depth(&mut rng), record(Shape::Prefix, &city, &prefix)),
            ];
            let avoid = [person.clone(), boss, city];
            let body = haystack(
                &mut rng,
                target_chars,
                &facts,
                &avoid,
                &[Shape::Supervisor, Shape::Workshop, Shape::Prefix],
            );
            Task {
                kind,
                prompt: format!(
                    "{body}\nWhat is the telephone prefix of the city where the workshop of the \
                     supervisor of {person} is?"
                ),
                answer: prefix,
            }
        }
    }
}

/// Whether `reply` contains the digits of `answer` (spaces, punctuation and words around them
/// do not matter).
pub fn passes(reply: &str, answer: &str) -> bool {
    let digits: String = reply.chars().filter(char::is_ascii_digit).collect();
    digits.contains(answer)
}
