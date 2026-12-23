//! egui shapes a right-to-left word correctly but sets words down left to right. This
//! hands it a row already in the order it is seen.

use std::ops::Range;

use unicode_bidi::{
    BidiClass, Direction, Level, ParagraphBidiInfo, bidi_class, get_base_direction,
};
use vino_ui::overlay::Span;

/// The direction of the first text that has one, for every row of a caption alike.
pub fn base_level<'a>(texts: impl IntoIterator<Item = &'a str>) -> Level {
    let first = texts
        .into_iter()
        .map(get_base_direction)
        .find(|direction| *direction != Direction::Mixed);
    match first {
        Some(Direction::Rtl) => Level::rtl(),
        _ => Level::ltr(),
    }
}

// egui shapes what comes from one font together and turns it round. Spaces and most punctuation
// come from the bundled font, which has no right-to-left letters, so words are shaped one by one
// (pinned by `tests::words_run_right_to_left`, `tests::left_to_right_spans_are_untouched`).
pub fn in_visual_order(spans: Vec<Span>, base: Level) -> Vec<Span> {
    let text: String = spans.iter().map(|span| span.text.as_str()).collect();
    let info = ParagraphBidiInfo::new(&text, Some(base));
    if !info.has_rtl() {
        return spans;
    }
    let (levels, runs) = info.visual_runs(0..text.len());
    let mut out = Vec::new();
    for run in runs {
        if levels[run.start].is_ltr() {
            out.extend(cut(&spans, &run).map(|(ink, at)| Span::new(&text[at], ink)));
            continue;
        }
        for piece in pieces(&text, run).into_iter().rev() {
            out.extend(cut(&spans, &piece).map(|(ink, at)| Span::new(mirrored(&text[at]), ink)));
        }
    }
    out
}

fn cut<'a>(
    spans: &'a [Span],
    range: &'a Range<usize>,
) -> impl Iterator<Item = (vino_ui::overlay::Ink, Range<usize>)> + 'a {
    let mut from = 0;
    spans.iter().filter_map(move |span| {
        let start = from.max(range.start);
        from += span.text.len();
        let end = from.min(range.end);
        (start < end).then_some((span.ink, start..end))
    })
}

/// A right-to-left run as its words, which egui turns round, and each character between them.
fn pieces(text: &str, run: Range<usize>) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut in_letters = false;
    for (i, c) in text[run.clone()].char_indices() {
        let at = run.start + i;
        let end = at + c.len_utf8();
        let letter = is_in_word(c);
        match out.last_mut() {
            Some(last) if letter && in_letters => last.end = end,
            _ => out.push(at..end),
        }
        in_letters = letter;
    }
    out
}

// BN has the zero-width non-joiner, which Persian writes inside words. The Arabic comma comes from
// the letters' font, so egui turns it round with them.
fn is_in_word(c: char) -> bool {
    const ARABIC_COMMA: char = '\u{60c}';
    c == ARABIC_COMMA
        || matches!(
            bidi_class(c),
            BidiClass::R | BidiClass::AL | BidiClass::NSM | BidiClass::BN
        )
}

fn mirrored(piece: &str) -> &str {
    match piece {
        "(" => ")",
        ")" => "(",
        "[" => "]",
        "]" => "[",
        "{" => "}",
        "}" => "{",
        "<" => ">",
        ">" => "<",
        "«" => "»",
        "»" => "«",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vino_ui::overlay::Ink;

    fn shown(text: &str) -> Vec<String> {
        in_visual_order(vec![Span::new(text, Ink::Text)], base_level([text]))
            .into_iter()
            .map(|span| span.text)
            .collect()
    }

    #[test]
    fn words_run_right_to_left() {
        assert_eq!(shown("שלום עולם"), ["עולם", " ", "שלום"]);
        assert_eq!(shown("مرحبا بالعالم"), ["بالعالم", " ", "مرحبا"]);
    }

    #[test]
    fn left_to_right_spans_are_untouched() {
        let spans = vec![
            Span::new("Hello", Ink::Text),
            Span::new(" (world) 語.", Ink::Muted),
        ];
        assert_eq!(in_visual_order(spans.clone(), Level::ltr()), spans);
    }

    #[test]
    fn a_full_stop_ends_up_left_of_its_sentence() {
        assert_eq!(shown("שלום."), [".", "שלום"]);
    }

    #[test]
    fn an_arabic_comma_stays_with_its_word() {
        assert_eq!(shown("مرحبا، بك"), ["بك", " ", "مرحبا،"]);
    }

    #[test]
    fn brackets_still_face_their_words() {
        assert_eq!(shown("(שלום)"), ["(", "שלום", ")"]);
    }

    #[test]
    fn numbers_and_latin_words_keep_their_own_order() {
        assert_eq!(
            shown("שלום 123 Open VINO"),
            ["Open VINO", " ", "123", " ", "שלום"]
        );
    }

    #[test]
    fn a_right_to_left_phrase_in_english_turns_round_in_place() {
        assert_eq!(
            shown("say שלום עולם now"),
            ["say ", "עולם", " ", "שלום", " now"]
        );
    }

    #[test]
    fn a_word_keeps_its_vowel_points_and_its_non_joiner() {
        assert_eq!(shown("שָׁלוֹם"), ["שָׁלוֹם"]);
        assert_eq!(shown("می\u{200c}خواهم"), ["می\u{200c}خواهم"]);
    }

    #[test]
    fn each_word_keeps_its_colour() {
        let spans = vec![Span::new("שלום", Ink::Text), Span::new(" עולם", Ink::Muted)];
        assert_eq!(
            in_visual_order(spans, Level::rtl()),
            [
                Span::new("עולם", Ink::Muted),
                Span::new(" ", Ink::Muted),
                Span::new("שלום", Ink::Text),
            ]
        );
    }

    #[test]
    fn the_first_word_with_a_direction_sets_the_captions() {
        assert_eq!(base_level(["12", "...", "שלום", "hello"]), Level::rtl());
        assert_eq!(base_level(["12", "hello", "שלום"]), Level::ltr());
        assert_eq!(base_level([]), Level::ltr());
    }
}
