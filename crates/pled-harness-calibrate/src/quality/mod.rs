//! θ_q: the prompt size above which answers measurably degrade (spec §6). Our own test, run
//! on every model: a needle and a three-hop chain among look-alike records, at 25/50/75/90%
//! of the window, several seeds each, scored by a program.

pub mod import;
pub mod tasks;

use pled_harness_types::{Effort, Message};
use serde::Serialize;

use crate::options::Options;
use crate::record::Recorder;
use crate::target::{Probe, SendError, Target};
use tasks::Kind;

#[cfg(test)]
#[path = "mod_tests.rs"]
mod mod_tests;

/// Room for the reasoning a model may spend before the digits.
pub(crate) const MAX_OUTPUT_TOKENS: u32 = 4_096;
/// Characters of a sample used to measure how the records tokenize.
pub(crate) const SAMPLE_CHARS: usize = 20_000;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Trial {
    pub fill: f32,
    pub seed: u32,
    pub kind: String,
    /// The prompt, as the provider counted it.
    pub input_tokens: u64,
    /// `None`: the request failed, the trial says nothing.
    pub passed: Option<bool>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct QualityRun {
    /// The generator seed for each trial is `run_seed ^ seed`.
    pub run_seed: u64,
    pub window_tokens: u32,
    pub pass_bar: f32,
    pub trials: Vec<Trial>,
}

/// Accuracy at one fill.
#[derive(Clone, Debug, PartialEq)]
pub struct FillResult {
    pub fill: f32,
    pub tokens: u64,
    pub passed: u32,
    pub counted: u32,
}

impl FillResult {
    pub fn accuracy(&self) -> f32 {
        self.passed as f32 / self.counted.max(1) as f32
    }
}

/// The result of reading a run.
#[derive(Clone, Debug, PartialEq)]
pub struct Threshold {
    pub tokens: Option<u32>,
    /// What the curve says, for the summary.
    pub finding: String,
}

impl QualityRun {
    /// Fills in ascending order with their accuracy and mean prompt size.
    pub fn curve(&self) -> Vec<FillResult> {
        let mut fills: Vec<f32> = self.trials.iter().map(|t| t.fill).collect();
        fills.sort_by(f32::total_cmp);
        fills.dedup();
        fills
            .into_iter()
            .map(|fill| {
                let at: Vec<&Trial> = self.trials.iter().filter(|t| t.fill == fill).collect();
                let counted: Vec<&&Trial> = at.iter().filter(|t| t.passed.is_some()).collect();
                let tokens = counted.iter().map(|t| t.input_tokens).sum::<u64>()
                    / counted.len().max(1) as u64;
                FillResult {
                    fill,
                    tokens,
                    passed: counted.iter().filter(|t| t.passed == Some(true)).count() as u32,
                    counted: counted.len() as u32,
                }
            })
            .collect()
    }

    /// θ_q: the prompt size of the last fill below which every fill passed the bar. All
    /// passing means no drop was seen (no threshold); a failing lowest fill means the test
    /// cannot place one (the model fails short prompts too, or answers unreadably).
    pub fn threshold(&self) -> Option<Threshold> {
        let curve = self.curve();
        let first = curve.first()?;
        let line = |r: &FillResult| {
            format!(
                "{:.0}% ({} tokens): {}/{}",
                r.fill * 100.0,
                r.tokens,
                r.passed,
                r.counted
            )
        };
        let curve_text = curve.iter().map(line).collect::<Vec<_>>().join("; ");
        if self
            .trials
            .iter()
            .any(|t| t.passed.is_none() || t.input_tokens == 0)
            || curve.windows(2).any(|p| p[0].tokens >= p[1].tokens)
        {
            return Some(Threshold {
                tokens: None,
                finding: format!(
                    "θ_q not placed: incomplete or unordered measurements ({curve_text})"
                ),
            });
        }
        if first.accuracy() < self.pass_bar {
            return Some(Threshold {
                tokens: None,
                finding: format!(
                    "θ_q not placed: the lowest fill already fails the {:.0}% bar ({curve_text})",
                    self.pass_bar * 100.0
                ),
            });
        }
        let passing = curve
            .iter()
            .take_while(|r| r.counted > 0 && r.accuracy() >= self.pass_bar)
            .count();
        let last_ok = &curve[passing - 1];
        if passing == curve.len() {
            return Some(Threshold {
                tokens: None,
                finding: format!(
                    "θ_q: no drop up to {} tokens ({curve_text})",
                    last_ok.tokens
                ),
            });
        }
        Some(Threshold {
            tokens: u32::try_from(last_ok.tokens).ok(),
            finding: format!(
                "θ_q {} tokens: accuracy holds to {:.0}% of the window and falls below the {:.0}% bar at {:.0}% ({curve_text})",
                last_ok.tokens,
                last_ok.fill * 100.0,
                self.pass_bar * 100.0,
                curve[passing].fill * 100.0
            ),
        })
    }
}

/// Runs the trials. `window` is the model's context window (the caller's to look up).
pub async fn run(
    target: &dyn Target,
    rec: &Recorder,
    opts: &Options,
    window: u32,
    log: &(dyn Fn(&str) + Send + Sync),
) -> Result<QualityRun, SendError> {
    let window = window.min(opts.quality_max_tokens);
    let mut run = QualityRun {
        run_seed: opts.run_seed,
        window_tokens: window,
        pass_bar: opts.quality_pass,
        trials: Vec::new(),
    };
    let density = sample_density(target, rec, opts).await;
    target.close_sessions().await;
    let chars_per_token = density?;
    for &fill in &opts.quality_fills {
        let target_chars = (f64::from(window) * f64::from(fill) * chars_per_token) as usize;
        for seed in 0..opts.quality_seeds {
            for kind in [Kind::Needle, Kind::MultiHop] {
                log(&format!(
                    "quality {:.0}% seed {seed} {}",
                    fill * 100.0,
                    kind.name()
                ));
                let task = tasks::build(kind, opts.run_seed ^ u64::from(seed), target_chars);
                let probe = Probe {
                    system: tasks::SYSTEM.to_string(),
                    messages: vec![Message::user(task.prompt)],
                    effort: Some(Effort::Low),
                    max_output_tokens: MAX_OUTPUT_TOKENS,
                    cache_key: format!("cal-q-{:x}-{seed}", opts.run_seed),
                };
                let label = format!("{} {:.0}% seed {seed}", kind.name(), fill * 100.0);
                let result = rec.send(target, "quality", &label, &probe).await;
                // A loop transport would otherwise turn the next task into a repeated turn.
                target.close_sessions().await;
                let (input_tokens, passed, error) = match result {
                    Ok(reading) if reading.usage.input_tokens == 0 => {
                        (0, None, Some("the provider reported no prompt size".into()))
                    }
                    Ok(reading) => (
                        reading.usage.input_tokens,
                        Some(tasks::passes(&reading.text, &task.answer)),
                        None,
                    ),
                    Err(err) => (0, None, Some(err.to_string())),
                };
                run.trials.push(Trial {
                    fill,
                    seed,
                    kind: kind.name().to_string(),
                    input_tokens,
                    passed,
                    error,
                });
            }
        }
    }
    Ok(run)
}

/// Characters per prompt token of the records themselves (digits and names tokenize denser
/// than prose): one small request of the same kind of text.
async fn sample_density(
    target: &dyn Target,
    rec: &Recorder,
    opts: &Options,
) -> Result<f64, SendError> {
    let task = tasks::build(Kind::Needle, opts.run_seed, SAMPLE_CHARS);
    let chars = task.prompt.len();
    let probe = Probe {
        system: tasks::SYSTEM.to_string(),
        messages: vec![Message::user(task.prompt)],
        effort: Some(Effort::Low),
        max_output_tokens: MAX_OUTPUT_TOKENS,
        cache_key: format!("cal-q-{:x}-density", opts.run_seed),
    };
    let reading = rec
        .send(target, "quality", "density sample", &probe)
        .await?;
    match reading.usage.input_tokens {
        0 => Err(SendError::Failed(
            "the provider reported no prompt size".into(),
        )),
        tokens => Ok(chars as f64 / tokens as f64),
    }
}
