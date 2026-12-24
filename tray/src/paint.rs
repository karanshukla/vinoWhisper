use vino_ui::egui::{Theme, Ui};
use vino_ui::overlay::{self, CaptionCard, Ink, Surface};

use crate::bidi;
use crate::captions::{Block, Captions, Span, Tone};
use crate::dictation::Pill;
use crate::rollup;
use crate::settings::TextSize;

pub const PILL_WIDTH: u32 = overlay::PILL_WIDTH as u32;
pub const PILL_HEIGHT: u32 = overlay::PILL_HEIGHT as u32;

const LOUD_SPEECH_RMS: f32 = 0.08;

pub fn logical_height(size: TextSize, stacked: bool) -> u32 {
    let lanes = if stacked { 2 } else { 1 };
    CaptionCard::new(size.caption_px()).height(lanes) as u32
}

fn meter(rms: f32) -> f32 {
    (rms / LOUD_SPEECH_RMS).sqrt().clamp(0.0, 1.0)
}

fn ink(tone: Tone, high_contrast: bool) -> Ink {
    match tone {
        Tone::Caption => Ink::Text,
        Tone::Pending | Tone::Dim => {
            if high_contrast {
                Ink::Text
            } else {
                Ink::Muted
            }
        }
        Tone::Good => Ink::Good,
        Tone::Warn => Ink::Warn,
        Tone::Bad => Ink::Error,
    }
}

fn inked(span: &Span, high_contrast: bool) -> overlay::Span {
    overlay::Span::new(span.text.clone(), ink(span.tone, high_contrast))
}

pub struct Frame<'a> {
    pub pixels: &'a mut [u8],
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

pub struct Painter {
    surface: Surface,
    session: Option<u64>,
    tops: Vec<Option<u64>>,
    high_contrast: bool,
}

impl Painter {
    pub fn new() -> Self {
        Painter {
            surface: Surface::new(),
            session: None,
            tops: Vec::new(),
            high_contrast: false,
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.surface.set_theme(theme);
    }

    pub fn set_high_contrast(&mut self, high: bool) {
        self.high_contrast = high;
    }

    pub fn paint(&mut self, frame: Frame, size: TextSize, captions: &Captions) {
        let blocks = captions.word_blocks();
        if self.session != Some(captions.session()) || self.tops.len() != blocks.len() {
            self.session = Some(captions.session());
            self.tops = vec![None; blocks.len()];
        }
        let high_contrast = self.high_contrast;
        let (_, status) = captions.status();
        let status: Vec<overlay::Span> = status.iter().map(|s| inked(s, high_contrast)).collect();
        let card = CaptionCard::new(size.caption_px());
        let tops = &mut self.tops;
        draw(&mut self.surface, frame, |ui| {
            let mut lanes = card.show(ui, &status, captions.degraded());
            for (block, top) in blocks.iter().zip(tops.iter_mut()) {
                let label = block.label.as_ref().map(|s| inked(s, high_contrast));
                lanes.lane(ui, label.as_ref(), |fits| {
                    rows(block, top, high_contrast, fits)
                });
            }
        });
    }

    pub fn paint_pill(&mut self, frame: Frame, pill: &Pill) {
        let tone = if pill.status && !self.high_contrast {
            Ink::Muted
        } else {
            Ink::Text
        };
        let text = overlay::Span::new(pill_text(&pill.text), tone);
        let high_contrast = self.high_contrast;
        draw(&mut self.surface, frame, |ui| {
            overlay::pill(
                ui,
                ink(pill.tone, high_contrast),
                pill.level.map(meter),
                &text,
            );
        });
    }
}

fn pill_text(text: &str) -> String {
    let span = overlay::Span::new(text, Ink::Text);
    bidi::in_visual_order(vec![span], bidi::base_level([text]))
        .into_iter()
        .map(|span| span.text)
        .collect()
}

fn draw(surface: &mut Surface, frame: Frame, ui: impl FnMut(&mut Ui)) {
    surface.paint(frame.pixels, frame.width, frame.height, frame.scale, ui);
}

fn rows(
    block: &Block,
    top: &mut Option<u64>,
    high_contrast: bool,
    fits: &dyn Fn(&str) -> bool,
) -> Vec<Vec<overlay::Span>> {
    let words = &block.words[rollup::from_top(&block.words, *top)..];
    let lines = rollup::wrap(words, fits);
    let shown = rollup::roll(words, &lines, top, overlay::CAPTION_LINES, block.message);
    let base = bidi::base_level(block.words.iter().map(|word| word.text.as_str()));
    let row = |line: &Vec<usize>| {
        let spans = line
            .iter()
            .enumerate()
            .map(|(i, &at)| {
                let space = if i == 0 { "" } else { " " };
                let text = format!("{space}{}", words[at].text);
                overlay::Span::new(text, ink(words[at].tone, high_contrast))
            })
            .collect();
        bidi::in_visual_order(spans, base)
    };
    lines[shown].iter().map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Event;

    fn cycle(words: &[&str]) -> Captions {
        let mut captions = Captions::new();
        captions.apply(Event::Cycle {
            confirmed: words.iter().map(|word| word.to_string()).collect(),
            pending: vec![],
            total_s: 1.0,
            language: String::new(),
            lane: String::new(),
        });
        captions
    }

    fn painted(painter: &mut Painter, size: TextSize, scale: f32, captions: &Captions) -> Vec<u8> {
        let height = (logical_height(size, captions.stacked()) as f32 * scale).round() as u32;
        let width = 900;
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let frame = Frame {
            pixels: &mut pixels,
            width,
            height,
            scale,
        };
        painter.paint(frame, size, captions);
        pixels
    }

    #[test]
    fn bigger_text_and_a_second_lane_ask_for_a_taller_surface() {
        let height = |size| logical_height(size, false);
        assert!(height(TextSize::Small) < height(TextSize::Medium));
        assert!(height(TextSize::Medium) < height(TextSize::Large));
        assert!(height(TextSize::Medium) < logical_height(TextSize::Medium, true));
    }

    #[test]
    fn confirmed_words_reach_the_screen() {
        let mut painter = Painter::new();
        let mut paint = |words: &[&str]| {
            let captions = cycle(words);
            painted(&mut painter, TextSize::Large, 1.5, &captions)
        };
        assert_ne!(paint(&["hello"]), paint(&["goodbye"]));
    }

    #[test]
    fn a_right_to_left_caption_runs_from_the_right_in_both_overlays() {
        let captions = cycle(&["שלום", "עולם"]);
        let block = captions.word_blocks().remove(0);
        let row = rows(&block, &mut None, false, &|_| true).remove(0);
        let text: String = row.into_iter().map(|span| span.text).collect();
        assert_eq!(text, "עולם שלום");
        assert_eq!(pill_text("שלום עולם"), "עולם שלום");
    }

    #[test]
    fn the_theme_changes_the_box() {
        let captions = cycle(&["hello"]);
        let mut painter = Painter::new();
        let mut middle = |theme| {
            painter.set_theme(theme);
            let pixels = painted(&mut painter, TextSize::Medium, 1.0, &captions);
            let right_of_the_words = (10 * 900 + 700) * 4;
            pixels[right_of_the_words]
        };
        assert!(middle(Theme::Dark) < 60);
        assert!(middle(Theme::Light) > 200);
    }

    #[test]
    fn a_long_caption_rolls_past_its_first_words() {
        let words = ["word"; 80];
        let captions = cycle(&words);
        let mut painter = Painter::new();
        painted(&mut painter, TextSize::Medium, 1.0, &captions);
        assert!(painter.tops[0].is_some_and(|top| top > 0));
    }

    #[test]
    fn the_meter_moves_for_quiet_speech_and_saturates_for_loud() {
        assert!(meter(0.005) > 0.2);
        assert_eq!(meter(1.0), 1.0);
        assert_eq!(meter(0.0), 0.0);
    }

    #[test]
    fn high_contrast_promotes_pending_and_dim_to_text_ink() {
        assert!(matches!(ink(Tone::Pending, false), Ink::Muted));
        assert!(matches!(ink(Tone::Dim, false), Ink::Muted));
        assert!(matches!(ink(Tone::Pending, true), Ink::Text));
        assert!(matches!(ink(Tone::Dim, true), Ink::Text));
    }
}
