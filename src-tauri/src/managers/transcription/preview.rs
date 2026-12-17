//! Live text for a model that can't stream: what has been said so far is
//! decoded again and again while the user speaks. Only the overlay sees it,
//! and the final text never depends on it.

use std::time::Duration;

use transcribe_cpp::Transcript;

const RATE: usize = 16_000;
/// Less than this says too little to be worth a run, and models make words up.
const MIN_AUDIO_SAMPLES: usize = RATE / 2;
/// New audio that calls for another run.
const STEP_SAMPLES: usize = RATE * 2 / 5;
/// Audio per run grows with what a run costs, so a slow model or computer
/// spends at most a third of its time on previews.
const COST_FACTOR: f64 = 3.0;

/// Decides when to decode again, and which of the words have settled.
#[derive(Default)]
pub(super) struct Preview {
    /// Where the last run's audio ended, in samples of the recording.
    end: usize,
    /// What the last run cost.
    cost: Duration,
    last: Option<Run>,
}

/// One preview run and the audio it decoded.
struct Run {
    start: usize,
    end: usize,
    transcript: Transcript,
}

impl Preview {
    /// Whether audio `start..end` should be decoded now. `paused` means no
    /// more has arrived for a moment, so even a little new audio is worth it.
    pub(super) fn due(&self, start: usize, end: usize, paused: bool) -> bool {
        let new = end.saturating_sub(self.end.max(start));
        if new == 0 || end - start < MIN_AUDIO_SAMPLES {
            return false;
        }
        let step = (self.cost.as_secs_f64() * COST_FACTOR * RATE as f64) as usize;
        paused || new >= step.max(STEP_SAMPLES)
    }

    /// Records a run over `start..end`. Returns its text as settled words,
    /// the ones this run and the last agree on, and the rest.
    pub(super) fn record(
        &mut self,
        start: usize,
        end: usize,
        cost: Duration,
        transcript: Transcript,
    ) -> (String, String) {
        let text = transcript.text.trim();
        let before = self
            .last
            .as_ref()
            .filter(|last| last.start == start)
            .map_or("", |last| last.transcript.text.trim());
        let (settled, rest) = text.split_at(agreed_len(before, text));
        let parts = (
            settled.trim_end().to_string(),
            rest.trim_start().to_string(),
        );
        self.end = end;
        self.cost = cost;
        self.last = Some(Run {
            start,
            end,
            transcript,
        });
        parts
    }

    /// The last run's transcript if it decoded exactly `start..end`: the same
    /// audio needs no second run.
    pub(super) fn take(&mut self, start: usize, end: usize) -> Option<Transcript> {
        self.last
            .take_if(|last| last.start == start && last.end == end)
            .map(|last| last.transcript)
    }
}

/// How many bytes of `text` are whole words that `before` starts with too.
fn agreed_len(before: &str, text: &str) -> usize {
    let mut len = 0;
    for (old, new) in before.split_whitespace().zip(text.split_whitespace()) {
        if old != new {
            break;
        }
        len = new.as_ptr() as usize - text.as_ptr() as usize + new.len();
    }
    len
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Transcript {
        Transcript {
            text: text.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn decodes_again_only_after_enough_new_audio() {
        let mut preview = Preview::default();
        assert!(!preview.due(0, RATE / 4, true));
        assert!(preview.due(0, RATE, false));
        preview.record(0, RATE, Duration::ZERO, said("Привет"));
        assert!(!preview.due(0, RATE, true), "nothing new");
        assert!(!preview.due(0, RATE + 1600, false));
        assert!(preview.due(0, RATE + 1600, true), "a pause shows the rest");
        assert!(preview.due(0, RATE + STEP_SAMPLES, false));
    }

    #[test]
    fn a_slow_run_waits_for_more_audio() {
        let mut preview = Preview::default();
        preview.record(0, RATE, Duration::from_secs(1), said("Привет"));
        assert!(!preview.due(0, 3 * RATE, false));
        assert!(preview.due(0, 4 * RATE, false));
    }

    #[test]
    fn words_settle_once_two_runs_agree() {
        let mut preview = Preview::default();
        let mut run = |start, end, text| preview.record(start, end, Duration::ZERO, said(text));
        let parts = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(run(0, 1, "Открой"), parts("", "Открой"));
        assert_eq!(run(0, 2, "Открой  новый"), parts("Открой", "новый"));
        assert_eq!(
            run(0, 3, "Открой новую вкладку"),
            parts("Открой", "новую вкладку")
        );
        // Audio after a cut has nothing to agree with yet.
        assert_eq!(run(3, 4, "Открой"), parts("", "Открой"));
    }

    #[test]
    fn a_run_is_reused_for_the_same_audio_only() {
        let mut preview = Preview::default();
        preview.record(5, 9, Duration::ZERO, said("да"));
        assert!(preview.take(5, 8).is_none());
        assert!(preview.take(0, 9).is_none());
        assert_eq!(preview.take(5, 9).unwrap().text, "да");
        assert!(preview.take(5, 9).is_none());
    }
}
