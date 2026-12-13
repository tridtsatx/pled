//! Synthetic dialogs of a known size: unique filler text (so no earlier run's cache is read),
//! built from pseudo-words a seeded generator draws, plus the edits the scenarios apply.

use pled_harness_types::Message;

/// xorshift64*: small, seedable, no dependency; the data only has to be unique and repeatable.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        // Zero is the one state xorshift never leaves.
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `0..n` (`n > 0`).
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n.max(1)
    }
}

/// FNV-1a: a short stable id of `text` (cache keys), not a digest.
pub fn short_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

const CONSONANTS: &[u8] = b"bdfgklmnprstvz";
const VOWELS: &[u8] = b"aeiou";

/// One pseudo-word of two or three syllables.
pub fn word(rng: &mut Rng) -> String {
    let syllables = 2 + rng.below(2) as usize;
    let mut out = String::with_capacity(syllables * 2);
    for _ in 0..syllables {
        out.push(CONSONANTS[rng.below(CONSONANTS.len() as u64) as usize] as char);
        out.push(VOWELS[rng.below(VOWELS.len() as u64) as usize] as char);
    }
    out
}

/// Space-separated pseudo-words of at least `chars` characters.
pub fn words(rng: &mut Rng, chars: usize) -> String {
    let mut out = String::with_capacity(chars + 8);
    while out.len() < chars {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&word(rng));
    }
    out
}

/// What the scenarios send: a system prompt and `pairs` of user and assistant messages, then
/// one more user message (the `tail`) the model answers. Every request of a scenario is a
/// prefix, an edit or an extension of one dialog, so what the provider reads back says where
/// its cache can resume. Extending a dialog keeps the previous request a strict prefix of the
/// next one, as in a real session: the old tail becomes a pair with a new reply.
#[derive(Clone, Debug)]
pub struct Dialog {
    pub system: String,
    pub pairs: Vec<(String, String)>,
    pub tail: String,
    /// Messages ever added: labels stay unique after a deletion.
    count: usize,
}

fn flip(text: &mut String) {
    if let Some(at) = text.find(": ").map(|i| i + 2)
        && let Some(old) = text.as_bytes().get(at)
    {
        let new = if *old == b'x' { "q" } else { "x" };
        text.replace_range(at..=at, new);
    }
}

impl Dialog {
    /// A dialog of just a tail of `tail_chars`, its system prompt carrying `nonce` (unique per
    /// run and scenario, so no cache of an earlier run is read).
    pub fn new(nonce: &str, rng: &mut Rng, tail_chars: usize) -> Self {
        Self {
            system: format!("Calibration {nonce}. Answer every question with the single word OK."),
            pairs: Vec::new(),
            tail: format!("Q0: {}", words(rng, tail_chars)),
            count: 1,
        }
    }

    pub fn turns(&self) -> usize {
        self.pairs.len()
    }

    /// The tail gets a reply of `reply_chars` and joins the pairs; a new tail of `tail_chars`.
    pub fn extend(&mut self, rng: &mut Rng, reply_chars: usize, tail_chars: usize) {
        let n = self.count;
        let reply = format!("A{n}: {}", words(rng, reply_chars));
        let tail = format!("Q{n}: {}", words(rng, tail_chars));
        let old = std::mem::replace(&mut self.tail, tail);
        self.pairs.push((old, reply));
        self.count += 1;
    }

    fn flatten(pairs: &[(String, String)]) -> Vec<Message> {
        pairs
            .iter()
            .flat_map(|(user, reply)| {
                [
                    Message::user(user.clone()),
                    Message::assistant_text(reply.clone()),
                ]
            })
            .collect()
    }

    /// Every pair, then the tail: the request a real session would send now.
    pub fn all(&self) -> Vec<Message> {
        let mut out = Self::flatten(&self.pairs);
        out.push(Message::user(self.tail.clone()));
        out
    }

    /// The first `pairs` pairs, then `ask` instead of the tail.
    pub fn prefix(&self, pairs: usize, ask: &str) -> Vec<Message> {
        let mut out = Self::flatten(&self.pairs[..pairs.min(self.pairs.len())]);
        out.push(Message::user(ask));
        out
    }

    /// One character of pair `pair`'s user message changed, right after its `Q<n>: ` label.
    pub fn with_char_edit(&self, pair: usize) -> Self {
        let mut edited = self.clone();
        if let Some((user, _)) = edited.pairs.get_mut(pair) {
            flip(user);
        }
        edited
    }

    /// The assistant reply of pair `pair` with one character changed.
    pub fn with_reply_edit(&self, pair: usize) -> Self {
        let mut edited = self.clone();
        if let Some((_, reply)) = edited.pairs.get_mut(pair) {
            flip(reply);
        }
        edited
    }

    /// Pair `pair` deleted: what a harness cut does to a history.
    pub fn without_pair(&self, pair: usize) -> Self {
        let mut cut = self.clone();
        if pair < cut.pairs.len() {
            cut.pairs.remove(pair);
        }
        cut
    }
}
