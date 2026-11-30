use std::ops::Range;

use crate::captions::Word;

pub fn from_top(words: &[Word], top: Option<u64>) -> usize {
    let Some(top) = top else {
        return 0;
    };
    words
        .iter()
        .position(|word| word.at.is_none_or(|at| at >= top))
        .unwrap_or(words.len())
}

pub fn wrap(words: &[Word], mut fits: impl FnMut(&str) -> bool) -> Vec<Vec<usize>> {
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut text = String::new();
    for (i, word) in words.iter().enumerate() {
        let candidate = format!("{text} {}", word.text);
        match lines.last_mut() {
            Some(line) if !word.breaks && fits(&candidate) => {
                line.push(i);
                text = candidate;
            }
            _ => {
                lines.push(vec![i]);
                text = word.text.clone();
            }
        }
    }
    lines
}

// Roll-up, as broadcast captions do: the top line only ever moves down the
// text, and only onto a confirmed word, so pending words that come and go
// cannot pull the lines back down (pinned by
// `tests::pending_words_that_shrink_do_not_scroll_back` and
// `tests::a_first_decode_longer_than_the_box_shows_its_start`). A message
// shows its end, where the fix is
// (pinned by `tests::a_long_message_shows_its_last_lines`).
pub fn roll(
    words: &[Word],
    lines: &[Vec<usize>],
    top: &mut Option<u64>,
    shown: usize,
    message: bool,
) -> Range<usize> {
    if lines.len() <= shown {
        return 0..lines.len();
    }
    if message {
        return lines.len() - shown..lines.len();
    }
    let mut first = lines.len() - shown;
    while first > 0 && words[lines[first][0]].at.is_none() {
        first -= 1;
    }
    if let Some(at) = words[lines[first][0]].at {
        *top = Some(at);
    }
    first..first + shown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::{Captions, Tone};
    use crate::protocol::Event;

    const WIDTH: usize = 20;
    const SHOWN: usize = 2;

    fn cycle(confirmed: &[&str], pending: &[&str]) -> Event {
        Event::Cycle {
            confirmed: confirmed.iter().map(|w| w.to_string()).collect(),
            pending: pending.iter().map(|w| w.to_string()).collect(),
            total_s: 1.0,
            language: String::new(),
            lane: String::new(),
        }
    }

    fn screen(captions: &Captions, top: &mut Option<u64>) -> Vec<String> {
        let block = captions.word_blocks().remove(0);
        let words = &block.words[from_top(&block.words, *top)..];
        let lines = wrap(words, |text| text.chars().count() <= WIDTH);
        let range = roll(words, &lines, top, SHOWN, block.message);
        lines[range]
            .iter()
            .map(|line| {
                line.iter()
                    .map(|&i| words[i].text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }

    fn word(text: &str, at: Option<u64>) -> Word {
        Word {
            text: text.into(),
            tone: if at.is_some() {
                Tone::Caption
            } else {
                Tone::Pending
            },
            at,
            breaks: false,
        }
    }

    #[test]
    fn lines_break_between_words_that_do_not_fit() {
        let words: Vec<Word> = ["aaaa", "bbbb", "cccc"]
            .into_iter()
            .map(|t| word(t, Some(0)))
            .collect();
        assert_eq!(wrap(&words, |t| t.len() <= 9), [vec![0, 1], vec![2]]);
    }

    #[test]
    fn a_paragraph_starts_a_line() {
        let mut words = vec![word("one", Some(0)), word("two", Some(1))];
        words[1].breaks = true;
        assert_eq!(wrap(&words, |_| true), [vec![0], vec![1]]);
    }

    #[test]
    fn a_word_too_long_for_any_line_gets_one_to_itself() {
        let words = vec![
            word("a", Some(0)),
            word("enormous", Some(1)),
            word("b", Some(2)),
        ];
        assert_eq!(wrap(&words, |t| t.len() <= 3), [vec![0], vec![1], vec![2]]);
    }

    #[test]
    fn the_first_line_sits_at_the_top_and_stays_there_as_the_second_fills() {
        let mut captions = Captions::new();
        let mut top = None;
        captions.apply(cycle(&["Hello"], &[]));
        assert_eq!(screen(&captions, &mut top), ["Hello"]);
        captions.apply(cycle(&["there", "my", "old", "friend,", "how"], &[]));
        assert_eq!(
            screen(&captions, &mut top),
            ["Hello there my old", "friend, how"]
        );
    }

    #[test]
    fn pending_words_that_shrink_do_not_scroll_back() {
        let mut captions = Captions::new();
        let mut top = None;
        captions.apply(cycle(
            &["one", "two", "three", "four", "five", "six", "seven"],
            &["eight", "nine", "ten"],
        ));
        let rolled = screen(&captions, &mut top);
        assert_eq!(rolled, ["five six seven eight", "nine ten"]);

        captions.apply(cycle(&[], &["eight"]));
        assert_eq!(
            screen(&captions, &mut top),
            ["five six seven eight"],
            "the top line holds; the second just empties"
        );
    }

    #[test]
    fn the_top_line_never_starts_on_a_pending_word() {
        let mut captions = Captions::new();
        let mut top = None;
        captions.apply(cycle(
            &["one", "two", "three", "four"],
            &["fivefivefive", "sixsixsix", "seven", "eight", "nine"],
        ));
        assert_eq!(
            screen(&captions, &mut top),
            ["one two three four", "fivefivefive"]
        );
        assert_eq!(top, Some(0), "the anchor stays on a confirmed word");
    }

    #[test]
    fn old_words_dropping_off_the_front_do_not_rewrap_the_lines_shown() {
        let mut captions = Captions::new();
        let mut top = None;
        let words: Vec<String> = (0..158).map(|i| format!("w{i}")).collect();
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        captions.apply(cycle(&refs, &[]));
        let before = screen(&captions, &mut top);

        captions.apply(cycle(&["a", "b", "c", "d", "e"], &[]));
        let after = screen(&captions, &mut top);
        assert!(
            after.iter().any(|line| line.starts_with(&before[1])),
            "{before:?} became {after:?}"
        );
    }

    #[test]
    fn a_long_message_shows_its_last_lines() {
        let words: Vec<Word> = ["a", "b", "c"].into_iter().map(|t| word(t, None)).collect();
        let lines = wrap(&words, |t| t.len() <= 1);
        let mut top = None;
        assert_eq!(roll(&words, &lines, &mut top, SHOWN, true), 1..3);
    }

    #[test]
    fn a_first_decode_longer_than_the_box_shows_its_start() {
        let mut captions = Captions::new();
        let mut top = None;
        captions.apply(cycle(
            &[],
            &[
                "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
            ],
        ));
        let first = screen(&captions, &mut top);
        assert_eq!(first, ["one two three four", "five six seven eight"]);

        captions.apply(cycle(
            &["one", "two"],
            &[
                "three", "four", "five", "six", "seven", "eight", "nine", "ten",
            ],
        ));
        assert_eq!(
            screen(&captions, &mut top),
            first,
            "the first word confirming does not move the lines"
        );
    }
}
