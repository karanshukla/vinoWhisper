use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::protocol::Event;

const PARAGRAPH_SILENCE_S: f64 = 2.5;

const KEEP_WORDS: usize = 160;

const LAG_HISTORY: usize = 8;

const NO_SIGNAL_AFTER_S: f64 = 3.0;

const STATUS_CHARS: usize = 72;

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Starting,
    Live,
    Stopped,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Caption,
    Pending,
    Dim,
    Good,
    Warn,
    Bad,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: String,
    pub tone: Tone,
}

impl Span {
    pub fn new(text: impl Into<String>, tone: Tone) -> Self {
        Span {
            text: text.into(),
            tone,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub tone: Tone,
    // Confirmed words only: the word's place in the session, which dropping
    // old words never changes, so the overlay can hold a line on it (pinned by
    // `rollup::tests::old_words_dropping_off_the_front_do_not_rewrap_the_lines_shown`).
    pub at: Option<u64>,
    pub breaks: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub label: Option<Span>,
    pub words: Vec<Word>,
    pub message: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    Break,
}

#[derive(Debug, Default)]
struct Flow {
    tokens: VecDeque<Token>,
    pending: Vec<String>,
    break_pending: bool,
    dropped: u64,
}

impl Flow {
    fn add_words(&mut self, words: Vec<String>) {
        for word in words {
            if self.break_pending && matches!(self.tokens.back(), Some(Token::Word(_))) {
                self.tokens.push_back(Token::Break);
            }
            self.break_pending = false;
            self.tokens.push_back(Token::Word(word));
        }
        while self.tokens.len() > KEEP_WORDS || matches!(self.tokens.front(), Some(Token::Break)) {
            self.tokens.pop_front();
            self.dropped += 1;
        }
    }

    fn pending_breaks(&self) -> bool {
        self.break_pending && !self.tokens.is_empty()
    }

    fn words(&self, show_pending: bool) -> Vec<Word> {
        let mut words = Vec::new();
        let mut breaks = false;
        for (i, token) in self.tokens.iter().enumerate() {
            match token {
                Token::Break => breaks = true,
                Token::Word(text) => words.push(Word {
                    text: text.clone(),
                    tone: Tone::Caption,
                    at: Some(self.dropped + i as u64),
                    breaks: std::mem::take(&mut breaks),
                }),
            }
        }
        if show_pending {
            let mut breaks = self.pending_breaks();
            words.extend(self.pending.iter().map(|text| Word {
                text: text.clone(),
                tone: Tone::Pending,
                at: None,
                breaks: std::mem::take(&mut breaks),
            }));
        }
        words
    }

    fn text(&self) -> String {
        let mut text = String::new();
        for token in &self.tokens {
            match token {
                Token::Word(word) => {
                    if !text.is_empty() && !text.ends_with('\n') {
                        text.push(' ');
                    }
                    text.push_str(word);
                }
                Token::Break => text.push('\n'),
            }
        }
        text
    }

    fn spans(&self, show_pending: bool) -> Vec<Span> {
        let text = self.text();
        let lead = if text.is_empty() || text.ends_with('\n') {
            ""
        } else if self.pending_breaks() {
            "\n"
        } else {
            " "
        };
        let mut spans = Vec::new();
        if !text.is_empty() {
            spans.push(Span::new(text, Tone::Caption));
        }
        if show_pending && !self.pending.is_empty() {
            spans.push(Span::new(
                format!("{lead}{}", self.pending.join(" ")),
                Tone::Pending,
            ));
        }
        spans
    }
}

const LANES: [&str; 2] = ["them", "you"];

static SESSIONS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub struct Captions {
    session: u64,
    flow: Flow,
    lanes: [Flow; 2],
    stacked: bool,
    phase: Phase,
    started_at: Instant,
    device: Option<String>,
    language: String,
    task: String,
    heard: String,
    speech: String,
    echo: Option<String>,
    degraded: bool,
    warning: Option<String>,
    cycles: VecDeque<f64>,
    silent_for: Option<f64>,
    hide_after_s: Option<f64>,
}

impl Default for Captions {
    fn default() -> Self {
        Self::new()
    }
}

impl Captions {
    pub fn new() -> Self {
        Captions {
            session: SESSIONS.fetch_add(1, Ordering::Relaxed),
            flow: Flow::default(),
            lanes: [Flow::default(), Flow::default()],
            stacked: false,
            phase: Phase::Starting,
            started_at: Instant::now(),
            device: None,
            language: String::new(),
            task: String::new(),
            heard: String::new(),
            speech: String::new(),
            echo: None,
            degraded: false,
            warning: None,
            cycles: VecDeque::new(),
            silent_for: None,
            hide_after_s: None,
        }
    }

    pub fn reset(&mut self) {
        let hide_after_s = self.hide_after_s;
        *self = Self::new();
        self.hide_after_s = hide_after_s;
    }

    pub fn set_hide_after(&mut self, seconds: u64) {
        self.hide_after_s = (seconds > 0).then_some(seconds as f64);
    }

    pub fn silent_long_enough_to_hide(&self) -> bool {
        self.phase == Phase::Live
            && matches!((self.silent_for, self.hide_after_s), (Some(silent), Some(limit)) if silent >= limit)
    }

    fn hiding_in(&self) -> Option<u64> {
        let silent = self.silent_for.filter(|s| *s >= NO_SIGNAL_AFTER_S)?;
        let left = self.hide_after_s? - silent;
        (left > 0.0).then(|| left.ceil() as u64)
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    pub fn device(&self) -> Option<&str> {
        self.device.as_deref()
    }

    pub fn degraded(&self) -> bool {
        self.degraded
    }

    pub fn frame(&self) -> ((Tone, Vec<Span>), Vec<Vec<Span>>, bool) {
        (self.status(), self.blocks(), self.degraded)
    }

    // Two-lane sessions get one block per speaker, them above you, so nothing
    // is relabelled mid-paragraph and pending words (which keep being revised
    // while the other lane decodes) stay off
    // (pinned by `tests::two_lanes_stack_them_above_you_with_no_pending_words`).
    pub fn stacked(&self) -> bool {
        self.stacked
    }

    // A translation is reworded between passes, so its pending words get replaced
    // rather than extended
    // (pinned by `tests::pending_words_are_hidden_while_translating_from_another_language`).
    fn shows_pending(&self) -> bool {
        let source = if self.heard.is_empty() {
            &self.language
        } else {
            &self.heard
        };
        self.task != "translate" || source == "en"
    }

    pub fn session(&self) -> u64 {
        self.session
    }

    pub fn word_blocks(&self) -> Vec<Block> {
        if !self.stacked {
            let mut words = self.flow.words(self.shows_pending());
            let message = words.is_empty();
            if message {
                let Span { text, tone } = self.placeholder();
                words = text
                    .split_whitespace()
                    .map(|text| Word {
                        text: text.to_owned(),
                        tone,
                        at: None,
                        breaks: false,
                    })
                    .collect();
            }
            return vec![Block {
                label: None,
                words,
                message,
            }];
        }
        LANES
            .iter()
            .zip(&self.lanes)
            .map(|(name, flow)| Block {
                label: Some(Span::new(*name, Tone::Dim)),
                words: flow.words(false),
                message: false,
            })
            .collect()
    }

    pub fn blocks(&self) -> Vec<Vec<Span>> {
        if !self.stacked {
            return vec![self.caption_spans()];
        }
        LANES
            .iter()
            .zip(&self.lanes)
            .map(|(name, flow)| {
                let mut spans = vec![Span::new(format!("{name} "), Tone::Dim)];
                spans.extend(flow.spans(false));
                spans
            })
            .collect()
    }

    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Ready {
                device,
                degraded,
                warnings,
                language,
                task,
            } => {
                self.device = Some(device);
                self.speech = speech_label(&language, &task, "");
                self.language = language;
                self.task = task;
                self.degraded = degraded;
                self.warning = warnings.into_iter().next();
                self.phase = Phase::Live;
            }
            Event::Cycle {
                confirmed,
                pending,
                total_s,
                language,
                lane,
            } => {
                self.phase = Phase::Live;
                if !language.is_empty() {
                    self.speech = speech_label(&self.language, &self.task, &language);
                    self.heard = language;
                }
                self.silent_for = None;
                if self.cycles.len() == LAG_HISTORY {
                    self.cycles.pop_front();
                }
                self.cycles.push_back(total_s);
                self.add_words(confirmed, pending, &lane);
            }
            // You being quiet on a call is not a fault in the signal
            // (pinned by `tests::your_own_silence_on_a_call_is_not_no_signal`).
            Event::Silence { lane, .. } if lane == "you" => {}
            Event::Silence {
                elapsed_s, lane, ..
            } => {
                self.silent_for = Some(elapsed_s);
                if elapsed_s >= PARAGRAPH_SILENCE_S {
                    // (pinned by `tests::a_pause_breaks_the_paragraph_only_once_a_word_arrives`)
                    self.flow.break_pending = true;
                    if let Some(flow) = self.lane_flow(&lane) {
                        flow.break_pending = true;
                    }
                }
            }
            Event::Flushed { lane, words } => self.flush_words(words, &lane),
            Event::Stopped { flushed } => {
                self.flow.add_words(flushed);
                self.clear_pending();
                self.ended();
            }
            Event::EchoStatus { reason, .. } => self.echo = Some(reason),
            Event::Hint { .. } => {}
            Event::Error { message } => self.fail(message),
        }
    }

    fn clear_pending(&mut self) {
        self.flow.pending.clear();
        for flow in &mut self.lanes {
            flow.pending.clear();
        }
    }

    pub fn fail(&mut self, message: impl Into<String>) {
        self.clear_pending();
        self.phase = Phase::Failed(message.into());
    }

    pub fn ended(&mut self) {
        if !matches!(self.phase, Phase::Failed(_)) {
            self.phase = Phase::Stopped;
        }
    }

    pub fn lag_s(&self) -> Option<f64> {
        if self.cycles.is_empty() {
            return None;
        }
        let mean = self.cycles.iter().sum::<f64>() / self.cycles.len() as f64;
        Some(2.0 * mean)
    }

    fn lane_flow(&mut self, lane: &str) -> Option<&mut Flow> {
        let at = LANES.iter().position(|name| *name == lane)?;
        self.lanes.get_mut(at)
    }

    fn add_words(&mut self, words: Vec<String>, pending: Vec<String>, lane: &str) {
        let stacked = LANES.contains(&lane);
        self.stacked |= stacked;
        if let Some(flow) = self.lane_flow(lane) {
            flow.pending = pending;
            flow.add_words(words);
        } else {
            self.flow.pending = pending;
            self.flow.add_words(words);
        }
    }

    fn flush_words(&mut self, words: Vec<String>, lane: &str) {
        match self.lane_flow(lane) {
            Some(flow) => flow.add_words(words),
            None => self.flow.add_words(words),
        }
    }

    pub fn caption_spans(&self) -> Vec<Span> {
        let mut spans = self.flow.spans(self.shows_pending());
        if spans.is_empty() {
            spans.push(self.placeholder());
        }
        spans
    }

    fn placeholder(&self) -> Span {
        match &self.phase {
            Phase::Starting => Span::new(
                format!(
                    "Starting ({}s)… Cold start takes 10–30s.",
                    self.started_at.elapsed().as_secs()
                ),
                Tone::Dim,
            ),
            Phase::Live if self.silent_for.is_some_and(|s| s >= NO_SIGNAL_AFTER_S) => {
                Span::new("Listening. Waiting for audio…", Tone::Dim)
            }
            Phase::Live => Span::new("Listening…", Tone::Dim),
            Phase::Stopped => Span::new("Captions stopped.", Tone::Dim),
            Phase::Failed(message) => Span::new(message.clone(), Tone::Bad),
        }
    }

    pub fn status(&self) -> (Tone, Vec<Span>) {
        let silent = self.silent_for.filter(|s| *s >= NO_SIGNAL_AFTER_S);
        let (dot, label) = match (&self.phase, silent) {
            (Phase::Starting, _) => (Tone::Warn, "starting".to_owned()),
            (Phase::Live, Some(seconds)) => (Tone::Bad, format!("no signal {seconds:.0}s")),
            (Phase::Live, None) => (Tone::Good, "live".to_owned()),
            (Phase::Stopped, _) => (Tone::Dim, "stopped".to_owned()),
            (Phase::Failed(_), _) => (Tone::Bad, "stopped".to_owned()),
        };

        // With no dot, the words carry the state
        // (pinned by `tests::sustained_silence_turns_the_status_red_and_says_so`).
        let label_tone = if dot == Tone::Bad {
            Tone::Bad
        } else {
            Tone::Dim
        };
        let mut spans = vec![Span::new(label, label_tone)];
        if let Some(device) = &self.device {
            spans.push(Span::new(" · ", Tone::Dim));
            let tone = if self.degraded { Tone::Warn } else { Tone::Dim };
            spans.push(Span::new(device.clone(), tone));
        }
        if !self.speech.is_empty() {
            spans.push(Span::new(format!(" · {}", self.speech), Tone::Dim));
        }
        if let Some(echo) = &self.echo {
            spans.push(Span::new(format!(" · echo {echo}"), Tone::Dim));
        }
        if self.phase == Phase::Live
            && let Some(seconds) = self.hiding_in()
        {
            spans.push(Span::new(format!(" · hiding in {seconds}s"), Tone::Warn));
        }
        if self.phase == Phase::Live
            && let Some(lag) = self.lag_s()
        {
            spans.push(Span::new(format!(" · lag ~{lag:.1}s"), Tone::Dim));
        }
        if self.degraded
            && let Some(warning) = &self.warning
        {
            spans.push(Span::new(
                format!(" · ⚠ {}", truncate(warning, STATUS_CHARS)),
                Tone::Warn,
            ));
        }
        if let Phase::Failed(message) = &self.phase
            && (!self.flow.tokens.is_empty() || self.stacked)
        {
            spans.push(Span::new(
                format!(" · {}", truncate(message, STATUS_CHARS)),
                Tone::Bad,
            ));
        }
        (dot, spans)
    }
}

fn speech_label(language: &str, task: &str, heard: &str) -> String {
    let language = match (language, heard) {
        ("", _) => return String::new(),
        (language, "") => language.to_owned(),
        (language, heard) => format!("{language}: {heard}"),
    };
    if task == "translate" {
        format!("{language} → en")
    } else {
        language
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let first_line = text.lines().next().unwrap_or("");
    if first_line.chars().count() <= max_chars {
        return first_line.to_owned();
    }
    let kept: String = first_line.chars().take(max_chars - 1).collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cycle(confirmed: &[&str], pending: &[&str]) -> Event {
        Event::Cycle {
            confirmed: confirmed.iter().map(|w| w.to_string()).collect(),
            pending: pending.iter().map(|w| w.to_string()).collect(),
            total_s: 1.2,
            language: String::new(),
            lane: String::new(),
        }
    }

    fn silence(elapsed_s: f64) -> Event {
        Event::Silence {
            elapsed_s,
            sink_muted: None,
            lane: String::new(),
        }
    }

    fn body(captions: &Captions) -> Vec<(String, Tone)> {
        captions
            .caption_spans()
            .into_iter()
            .map(|span| (span.text, span.tone))
            .collect()
    }

    #[test]
    fn confirmed_words_come_first_and_pending_ones_follow_dimmed() {
        let mut captions = Captions::new();
        captions.apply(cycle(&["Hello,", "world."], &["And"]));
        assert_eq!(
            body(&captions),
            vec![
                ("Hello, world.".to_owned(), Tone::Caption),
                (" And".to_owned(), Tone::Pending),
            ]
        );
    }

    #[test]
    fn a_pause_breaks_the_paragraph_only_once_a_word_arrives() {
        let mut captions = Captions::new();
        captions.apply(cycle(&["first."], &[]));
        captions.apply(silence(PARAGRAPH_SILENCE_S + 1.0));
        captions.apply(silence(PARAGRAPH_SILENCE_S + 2.0));
        assert_eq!(
            body(&captions)[0].0,
            "first.",
            "no break until a word needs it"
        );

        captions.apply(cycle(&["second."], &[]));
        assert_eq!(body(&captions)[0].0, "first.\nsecond.");
    }

    #[test]
    fn a_short_pause_is_a_breath_not_a_paragraph() {
        let mut captions = Captions::new();
        captions.apply(cycle(&["one"], &[]));
        captions.apply(silence(1.0));
        captions.apply(cycle(&["two"], &[]));
        assert_eq!(body(&captions)[0].0, "one two");
    }

    #[test]
    fn a_session_never_opens_on_a_break() {
        let mut captions = Captions::new();
        captions.apply(silence(10.0));
        captions.apply(cycle(&["hello"], &[]));
        assert_eq!(body(&captions)[0].0, "hello");
    }

    #[test]
    fn old_words_are_dropped_but_the_newest_stay() {
        let mut captions = Captions::new();
        let words: Vec<String> = (0..KEEP_WORDS * 2).map(|i| format!("w{i}")).collect();
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        captions.apply(cycle(&refs, &[]));
        let text = &body(&captions)[0].0;
        assert_eq!(text.split(' ').count(), KEEP_WORDS);
        assert!(text.ends_with(&format!("w{}", KEEP_WORDS * 2 - 1)));
    }

    #[test]
    fn stopping_releases_the_flushed_words_and_clears_pending() {
        let mut captions = Captions::new();
        captions.apply(cycle(&["almost"], &["done"]));
        captions.apply(Event::Stopped {
            flushed: vec!["done".into()],
        });
        assert_eq!(
            body(&captions),
            vec![("almost done".to_owned(), Tone::Caption)]
        );
        assert_eq!(captions.phase(), &Phase::Stopped);
    }

    #[test]
    fn an_error_with_nothing_on_screen_takes_the_body() {
        let mut captions = Captions::new();
        captions.apply(Event::Error {
            message: "The transcription server is not reachable.".into(),
        });
        assert_eq!(
            body(&captions),
            vec![(
                "The transcription server is not reachable.".to_owned(),
                Tone::Bad
            )]
        );
    }

    #[test]
    fn an_error_after_words_goes_on_the_status_line_and_the_words_stay() {
        let mut captions = Captions::new();
        captions.apply(cycle(&["kept"], &[]));
        captions.fail("Capture failed: pw-record exited with status 1");
        assert_eq!(body(&captions)[0].0, "kept");
        let (dot, status) = captions.status();
        assert_eq!(dot, Tone::Bad);
        assert!(
            status
                .iter()
                .any(|span| span.tone == Tone::Bad && span.text.contains("pw-record exited"))
        );
    }

    #[test]
    fn the_process_ending_does_not_overwrite_the_reason_it_failed() {
        let mut captions = Captions::new();
        captions.fail("Capture failed");
        captions.ended();
        assert_eq!(captions.phase(), &Phase::Failed("Capture failed".into()));
    }

    #[test]
    fn lag_is_twice_the_mean_cycle() {
        let mut captions = Captions::new();
        assert_eq!(captions.lag_s(), None);
        for total_s in [1.0, 2.0, 3.0] {
            captions.apply(Event::Cycle {
                confirmed: vec![],
                pending: vec![],
                total_s,
                language: String::new(),
                lane: String::new(),
            });
        }
        assert_eq!(captions.lag_s(), Some(4.0));
    }

    #[test]
    fn a_degraded_device_is_coloured_and_carries_its_warning() {
        let mut captions = Captions::new();
        captions.apply(Event::Ready {
            device: "CPU".into(),
            degraded: true,
            warnings: vec!["No NPU found; captions will lag far more than on the NPU.".into()],
            language: String::new(),
            task: String::new(),
        });
        let (_, status) = captions.status();
        assert!(
            status
                .iter()
                .any(|s| s.text == "CPU" && s.tone == Tone::Warn)
        );
        assert!(
            status
                .iter()
                .any(|s| s.text.contains("No NPU found") && s.tone == Tone::Warn)
        );
        assert!(captions.degraded());
    }

    #[test]
    fn the_configured_language_and_translate_show_after_the_device() {
        let status = |language: &str, task: &str| {
            let mut captions = Captions::new();
            captions.apply(Event::Ready {
                device: "NPU".into(),
                degraded: false,
                warnings: vec![],
                language: language.into(),
                task: task.into(),
            });
            let text: String = captions
                .status()
                .1
                .iter()
                .map(|s| s.text.as_str())
                .collect();
            text
        };
        assert_eq!(status("fr", "transcribe"), "live · NPU · fr");
        assert_eq!(status("auto", "translate"), "live · NPU · auto → en");
        assert_eq!(status("", ""), "live · NPU");
    }

    #[test]
    fn pending_words_are_hidden_while_translating_from_another_language() {
        let shown = |language: &str, task: &str, heard: &str| {
            let mut captions = Captions::new();
            captions.apply(Event::Ready {
                device: "NPU".into(),
                degraded: false,
                warnings: vec![],
                language: language.into(),
                task: task.into(),
            });
            captions.apply(Event::Cycle {
                confirmed: vec!["Hello".into()],
                pending: vec!["there".into()],
                total_s: 1.0,
                language: heard.into(),
                lane: String::new(),
            });
            let spans: Vec<String> = body(&captions).into_iter().map(|(text, _)| text).collect();
            let words: Vec<String> = captions.word_blocks()[0]
                .words
                .iter()
                .map(|word| word.text.clone())
                .collect();
            assert_eq!(
                spans.concat(),
                words.join(" "),
                "the overlay and the frame agree"
            );
            words.len() == 2
        };
        assert!(!shown("auto", "translate", "es"));
        assert!(
            !shown("auto", "translate", ""),
            "not yet known to be English"
        );
        assert!(!shown("fr", "translate", ""));
        assert!(
            shown("auto", "translate", "en"),
            "English in is a transcript"
        );
        assert!(shown("en", "transcribe", ""));
        assert!(shown("auto", "transcribe", "es"));
    }

    #[test]
    fn the_language_heard_in_auto_mode_replaces_the_bare_auto() {
        let status = |task: &str, heard: &str| {
            let mut captions = Captions::new();
            captions.apply(Event::Ready {
                device: "NPU".into(),
                degraded: false,
                warnings: vec![],
                language: "auto".into(),
                task: task.into(),
            });
            captions.apply(Event::Cycle {
                confirmed: vec![],
                pending: vec![],
                total_s: 1.0,
                language: heard.into(),
                lane: String::new(),
            });
            let text: String = captions
                .status()
                .1
                .iter()
                .map(|s| s.text.as_str())
                .collect();
            text
        };
        assert!(status("transcribe", "fr").starts_with("live · NPU · auto: fr ·"));
        assert!(status("translate", "de").starts_with("live · NPU · auto: de → en ·"));
        assert!(status("translate", "").starts_with("live · NPU · auto → en ·"));
    }

    #[test]
    fn the_npu_is_not_a_warning() {
        let mut captions = Captions::new();
        captions.apply(Event::Ready {
            device: "NPU".into(),
            degraded: false,
            warnings: vec![],
            language: String::new(),
            task: String::new(),
        });
        let (dot, status) = captions.status();
        assert_eq!(dot, Tone::Good);
        assert!(!status.iter().any(|s| s.tone == Tone::Warn));
    }

    #[test]
    fn silence_that_changes_nothing_on_screen_leaves_the_frame_alone() {
        let mut captions = Captions::new();
        captions.apply(cycle(&["hello"], &["there"]));
        captions.apply(silence(0.5));
        let quiet = captions.frame();
        captions.apply(silence(1.0));
        assert_eq!(captions.frame(), quiet, "a breath redraws nothing");
        captions.apply(silence(NO_SIGNAL_AFTER_S + 1.0));
        assert_ne!(captions.frame(), quiet, "no signal does");
    }

    #[test]
    fn sustained_silence_turns_the_status_red_and_says_so() {
        let mut captions = Captions::new();
        captions.apply(Event::Ready {
            device: "NPU".into(),
            degraded: false,
            warnings: vec![],
            language: String::new(),
            task: String::new(),
        });
        captions.apply(silence(1.0));
        assert_eq!(captions.status().0, Tone::Good, "a breath is not a fault");
        captions.apply(silence(12.0));
        let (dot, status) = captions.status();
        assert_eq!(dot, Tone::Bad);
        assert_eq!(status[0].text, "no signal 12s");
        assert_eq!(status[0].tone, Tone::Bad, "with no dot, the words turn red");
    }

    fn status_text(captions: &Captions) -> String {
        captions
            .status()
            .1
            .iter()
            .map(|s| s.text.as_str())
            .collect()
    }

    fn live(hide_after_s: u64) -> Captions {
        let mut captions = Captions::new();
        captions.set_hide_after(hide_after_s);
        captions.apply(Event::Ready {
            device: "NPU".into(),
            degraded: false,
            warnings: vec![],
            language: String::new(),
            task: String::new(),
        });
        captions
    }

    #[test]
    fn silence_counts_down_to_hiding() {
        let mut captions = live(15);
        captions.apply(silence(1.0));
        assert_eq!(
            status_text(&captions),
            "live · NPU",
            "a breath shows no countdown"
        );
        captions.apply(silence(4.2));
        assert_eq!(status_text(&captions), "no signal 4s · NPU · hiding in 11s");
        assert!(!captions.silent_long_enough_to_hide());
        captions.apply(silence(14.6));
        assert!(status_text(&captions).ends_with("hiding in 1s"));
        captions.apply(silence(15.0));
        assert!(captions.silent_long_enough_to_hide());
    }

    #[test]
    fn speech_stops_the_countdown() {
        let mut captions = live(15);
        captions.apply(silence(10.0));
        captions.apply(cycle(&["back"], &[]));
        assert_eq!(status_text(&captions), "live · NPU · lag ~2.4s");
        assert!(!captions.silent_long_enough_to_hide());
    }

    #[test]
    fn zero_never_hides() {
        let mut captions = live(0);
        captions.apply(silence(600.0));
        assert!(!status_text(&captions).contains("hiding"));
        assert!(!captions.silent_long_enough_to_hide());
    }

    #[test]
    fn the_hide_delay_survives_a_new_session() {
        let mut captions = live(5);
        captions.reset();
        captions.apply(Event::Ready {
            device: "NPU".into(),
            degraded: false,
            warnings: vec![],
            language: String::new(),
            task: String::new(),
        });
        captions.apply(silence(5.0));
        assert!(captions.silent_long_enough_to_hide());
    }

    #[test]
    fn long_warnings_are_cut_to_one_line() {
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("first line\nsecond", 20), "first line");
        assert_eq!(truncate("abcdefghijk", 5), "abcd…");
    }

    fn lane_cycle(lane: &str, words: &[&str]) -> Event {
        Event::Cycle {
            confirmed: words.iter().map(|w| w.to_string()).collect(),
            pending: vec![],
            total_s: 1.2,
            language: String::new(),
            lane: lane.into(),
        }
    }

    fn lane_text(captions: &Captions) -> Vec<String> {
        captions
            .blocks()
            .into_iter()
            .map(|block| block.iter().map(|span| span.text.as_str()).collect())
            .collect()
    }

    #[test]
    fn two_lanes_stack_them_above_you_with_no_pending_words() {
        let mut captions = Captions::new();
        assert!(!captions.stacked());
        captions.apply(lane_cycle("you", &["Good,", "thanks."]));
        captions.apply(Event::Cycle {
            confirmed: vec!["How".into(), "are".into()],
            pending: vec!["you?".into()],
            total_s: 1.2,
            language: String::new(),
            lane: "them".into(),
        });
        captions.apply(Event::Flushed {
            lane: "them".into(),
            words: vec!["Great.".into()],
        });

        assert!(captions.stacked());
        assert_eq!(
            lane_text(&captions),
            ["them How are Great.", "you Good, thanks."]
        );
    }

    #[test]
    fn one_source_stays_one_block_with_its_pending_words() {
        let mut captions = Captions::new();
        captions.apply(cycle(&["Hello"], &["there"]));

        assert!(!captions.stacked());
        assert_eq!(lane_text(&captions), ["Hello there"]);
    }

    #[test]
    fn your_own_silence_on_a_call_is_not_no_signal() {
        let mut captions = Captions::new();
        captions.apply(lane_cycle("them", &["Hello"]));
        captions.apply(Event::Silence {
            elapsed_s: 90.0,
            sink_muted: None,
            lane: "you".into(),
        });

        let (dot, _) = captions.status();
        assert_eq!(dot, Tone::Good);
    }

    #[test]
    fn the_status_says_what_echo_cancellation_chose() {
        let mut captions = Captions::new();
        captions.apply(Event::EchoStatus {
            mode: "auto".into(),
            active: false,
            reason: "off: Bluetooth".into(),
        });

        let text: String = captions
            .status()
            .1
            .iter()
            .map(|s| s.text.as_str())
            .collect();
        assert!(text.contains("echo off: Bluetooth"), "{text}");
    }
}
