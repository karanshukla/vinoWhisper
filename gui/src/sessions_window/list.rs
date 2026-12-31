use super::*;

impl SessionsWindow {
    pub(super) fn list(&mut self, ui: &mut egui::Ui, state: &SessionsState) {
        let listing = match &state.listing {
            Some(Ok(listing)) => Some(listing.clone()),
            _ => None,
        };
        self.export_notice(ui, state);
        self.open_notice(ui, state);
        self.import_notice(ui, state);
        if listing.as_ref().is_some_and(|l| !l.model_ready) {
            ui.add_space(12.0);
            widgets::banner(
                ui,
                Tone::Warn,
                "Download the summary model in Settings (Cleanup).",
                |ui| {
                    if ui.add(Button::secondary("Open settings").small()).clicked() {
                        forward::open_settings("cleanup");
                    }
                },
            );
        }
        if !self.save_transcripts {
            ui.add_space(12.0);
            widgets::banner(
                ui,
                Tone::Info,
                "Transcript saving is off. New sessions won't be saved.",
                |ui| {
                    if ui.add(Button::secondary("Open settings").small()).clicked() {
                        forward::open_settings("captions");
                    }
                },
            );
        }
        if let Some(listing) = listing.as_ref().filter(|l| l.backfill > 0) {
            let count = listing.backfill;
            ui.add_space(12.0);
            let what = format!("{count} transcript{}", if count == 1 { "" } else { "s" });
            let explain = |ui: &mut egui::Ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(format!("{what} saved as plain text")).family(theme::semibold()),
                );
                widgets::small(
                    ui,
                    "Convert older plain-text transcripts so they can be summarised.",
                );
            };
            let convert = |ui: &mut egui::Ui| {
                let button = ui.add_enabled(!state.busy, Button::tonal("Bundle and summarise"));
                if a11y::for_what(button, &what).clicked() {
                    self.act(ui.ctx(), "backfill", None);
                }
            };
            widgets::card(ui, |ui| {
                if is_narrow(ui.ctx()) {
                    ui.vertical(explain);
                    ui.add_space(8.0);
                    convert(ui);
                    return;
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        convert(ui);
                        ui.with_layout(Layout::top_down(Align::Min), explain);
                    });
                });
            });
        }

        if !state.error.is_empty()
            && widgets::toast(
                ui.ctx(),
                Tone::Error,
                &format!("Action failed: {}", state.error),
            )
        {
            crate::lock(&self.state).error.clear();
        }
        match &state.listing {
            None => {
                a11y::live(&widgets::chip(ui, ChipKind::Neutral, "Reading…"));
            }
            Some(Err(why)) => {
                widgets::banner(ui, Tone::Error, why, |_| {});
            }
            Some(Ok(listing)) if listing.sessions.is_empty() => {
                widgets::empty_state(
                    ui,
                    "No saved sessions yet. Captions are saved here when they stop, or import a recording.",
                    |_| {},
                );
            }
            Some(Ok(listing)) => {
                overview(ui, &listing.sessions);
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let by_day = |a: &sessions::Entry, b: &sessions::Entry| day(a) == day(b);
                    for entries in listing.sessions.chunk_by(by_day) {
                        widgets::group_label(ui, &day(&entries[0]));
                        ui.add_space(4.0);
                        for (index, entry) in entries.iter().enumerate() {
                            if index > 0 {
                                row_rule(ui);
                            }
                            self.card(ui, entry, listing, state.busy);
                            self.export_panel(ui, &entry.path);
                        }
                    }
                });
            }
        }
    }

    pub(super) fn card(
        &mut self,
        ui: &mut egui::Ui,
        entry: &sessions::Entry,
        listing: &Listing,
        busy: bool,
    ) {
        let p = theme::palette(ui.ctx());
        let path = entry.path.clone();
        let deleting = self.confirm_delete.as_ref() == Some(&path);
        let openable = entry.error.is_none() && !deleting;
        let background = ui.painter().add(egui::Shape::Noop);
        // CLICK alone takes no Tab stop: the row's buttons and menu already
        // offer what a click on it does.
        let sense = if openable {
            egui::Sense::CLICK
        } else {
            egui::Sense::hover()
        };
        let row = ui.scope_builder(egui::UiBuilder::new().id_salt(&path).sense(sense), |ui| {
            // A selectable label would take the row's clicks.
            ui.style_mut().interaction.selectable_labels = false;
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(ROW_OUTDENT, 10))
                // Out by the padding, so the tiles line up with the day above.
                .outer_margin(egui::Margin::symmetric(-ROW_OUTDENT, 0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.card_row(ui, entry, listing, busy, deleting);
                })
                .response
                .rect
        });
        let fill = if deleting {
            p.error_tint
        } else if openable && row.response.contains_pointer() {
            p.field
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().set(
            background,
            egui::Shape::rect_filled(
                row.inner.expand2(egui::vec2(f32::from(ROW_OUTDENT), 0.0)),
                theme::shape::MEDIUM,
                fill,
            ),
        );
        if openable && row.response.clicked() {
            self.open_part(ui.ctx(), entry, best_part(entry));
        }
    }

    fn card_row(
        &mut self,
        ui: &mut egui::Ui,
        entry: &sessions::Entry,
        listing: &Listing,
        busy: bool,
        deleting: bool,
    ) {
        // (pinned by `sessions_window::tests::a_narrow_delete_still_asks_its_whole_question`)
        let buttons_below = deleting && is_narrow(ui.ctx());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !deleting {
                    self.card_actions(ui, entry, listing, busy);
                } else if !buttons_below {
                    self.delete_actions(ui, entry);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    widgets::file_tile(ui, source_icon(entry), TILE);
                    ui.add_space(TILE_GAP - ui.spacing().item_spacing.x);
                    ui.vertical(|ui| card_text(ui, entry, listing, deleting));
                });
            });
        });
        if buttons_below {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.delete_actions(ui, entry);
                });
            });
        }
    }

    fn delete_actions(&mut self, ui: &mut egui::Ui, entry: &sessions::Entry) {
        if ui
            .add(Button::destructive("Delete session").small())
            .clicked()
        {
            self.confirm_delete = None;
            self.act(ui.ctx(), "delete", Some(entry.path.clone()));
        }
        if ui.add(Button::ghost("Cancel").small()).clicked() {
            self.confirm_delete = None;
        }
    }

    fn open_part(&mut self, ctx: &egui::Context, entry: &sessions::Entry, part: Part) {
        self.stop_reading_unless(Some(&entry.path));
        self.open(
            ctx,
            Target {
                path: entry.path.clone(),
                part,
                at_s: None,
            },
        );
    }

    pub(super) fn card_actions(
        &mut self,
        ui: &mut egui::Ui,
        entry: &sessions::Entry,
        listing: &Listing,
        busy: bool,
    ) {
        let name = entry.label();
        let path = entry.path.clone();
        let readable = entry.error.is_none();
        let can_summarise = readable && !busy && !listing.waiting(entry);
        // (pinned by `sessions_window::tests::a_narrow_row_moves_its_buttons_into_the_menu`)
        let narrow = is_narrow(ui.ctx());
        let more = a11y::for_what(
            widgets::icon_button(ui, ButtonKind::Secondary, Icon::More, "More"),
            &name,
        );
        egui::Popup::menu(&more).show(|ui| {
            ui.set_min_width(200.0);
            if narrow {
                if entry.summary && ui.add_enabled(readable, MenuItem::new("Summary")).clicked() {
                    self.open_part(ui.ctx(), entry, Part::Summary);
                }
                if ui
                    .add_enabled(readable, MenuItem::new("Transcript"))
                    .clicked()
                {
                    self.open_part(ui.ctx(), entry, Part::Transcript);
                }
                if !entry.summary
                    && ui
                        .add_enabled(can_summarise, MenuItem::new("Summarise"))
                        .clicked()
                {
                    self.act(ui.ctx(), "summarise", Some(path.clone()));
                }
                widgets::menu_rule(ui);
            }
            if entry.summary
                && ui
                    .add_enabled(can_summarise, MenuItem::new("Summarise again"))
                    .clicked()
            {
                self.act(ui.ctx(), "summarise", Some(path.clone()));
            }
            if entry.summary
                && ui
                    .add_enabled(!busy, MenuItem::new("Delete summary").danger())
                    .clicked()
            {
                self.act(ui.ctx(), "delete-summary", Some(path.clone()));
            }
            if ui.add(MenuItem::new("Show in folder")).clicked() {
                sessions::show_in_folder(&path);
            }
            if ui.add_enabled(readable, MenuItem::new("Export…")).clicked() {
                self.ask_export(path.clone(), Scope::Both, entry.summary);
            }
            let part = best_part(entry);
            if self.speaker.is_some() {
                let label = if self.reading(&path) {
                    "Stop reading"
                } else {
                    "Read aloud"
                };
                if ui.add_enabled(readable, MenuItem::new(label)).clicked() {
                    self.read_aloud(&path, part);
                }
            }
            for choice in [OpenIn::WordProcessor, OpenIn::TextEditor] {
                let label = format!("Open in {}", sessions::open_in_label(choice).to_lowercase());
                if ui.add_enabled(readable, MenuItem::new(&label)).clicked() {
                    self.open_with(ui.ctx(), path.clone(), part, choice);
                }
            }
            widgets::menu_rule(ui);
            if ui
                .add_enabled(!busy, MenuItem::new("Delete…").danger())
                .clicked()
            {
                self.confirm_delete = Some(path.clone());
            }
        });
        if narrow {
            return;
        }
        if entry.summary {
            if a11y::for_what(
                ui.add_enabled(readable, Button::tonal("Summary").small()),
                &name,
            )
            .clicked()
            {
                self.open_part(ui.ctx(), entry, Part::Summary);
            }
        } else if a11y::for_what(
            ui.add_enabled(can_summarise, Button::secondary("Summarise").small()),
            &name,
        )
        .clicked()
        {
            self.act(ui.ctx(), "summarise", Some(path));
        }
        if a11y::for_what(
            ui.add_enabled(readable, Button::ghost("Transcript").small()),
            &name,
        )
        .clicked()
        {
            self.open_part(ui.ctx(), entry, Part::Transcript);
        }
    }
}

pub(super) const TILE: f32 = 36.0;
pub(super) const TILE_GAP: f32 = 12.0;
const ROW_OUTDENT: i8 = 10;

fn best_part(entry: &sessions::Entry) -> Part {
    if entry.summary {
        Part::Summary
    } else {
        Part::Transcript
    }
}

fn day(entry: &sessions::Entry) -> String {
    entry
        .day_and_time()
        .map_or_else(|| "Undated".to_owned(), |(day, _)| day)
}

fn source_icon(entry: &sessions::Entry) -> Icon {
    if entry.error.is_some() {
        return Icon::Warning;
    }
    match entry.source.as_deref() {
        Some("microphone") => Icon::Mic,
        Some("system audio") => Icon::Speaker,
        Some("microphone and system audio") => Icon::Headphones,
        _ => Icon::Waveform,
    }
}

fn overview(ui: &mut egui::Ui, entries: &[sessions::Entry]) {
    let n = entries.len();
    let seconds = entries.iter().filter_map(|entry| entry.duration_s).sum();
    let count = format!("{n} session{}", if n == 1 { "" } else { "s" });
    ui.add_space(12.0);
    widgets::small(ui, format!("{count} · {}", sessions::length(seconds)));
}

fn row_rule(ui: &egui::Ui) {
    let p = theme::palette(ui.ctx());
    let left = ui.max_rect().left() + TILE + TILE_GAP;
    ui.painter().hline(
        left..=ui.max_rect().right(),
        ui.cursor().top(),
        egui::Stroke::new(1.0_f32, p.rule),
    );
}

fn card_text(ui: &mut egui::Ui, entry: &sessions::Entry, listing: &Listing, deleting: bool) {
    let p = theme::palette(ui.ctx());
    ui.spacing_mut().item_spacing.y = 2.0;
    let name = entry.label();
    let shown = ui.add(egui::Label::new(RichText::new(&name).family(theme::semibold())).truncate());
    a11y::heading(&shown, &name, 3);
    session_hover_preview(shown, entry, &name);
    let line = |ui: &mut egui::Ui, text: &str, color: Color32| {
        ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).truncate())
    };
    if deleting {
        line(ui, "Delete this session and its summary?", p.error);
        return;
    }
    let mut facts = Vec::new();
    if let Some((_, time)) = entry.day_and_time().filter(|_| entry.error.is_none()) {
        facts.push(time.to_owned());
    }
    facts.extend(entry.facts());
    if !facts.is_empty() {
        line(ui, &facts.join(" · "), p.muted);
    }
    if let Some(error) = &entry.error {
        a11y::live(&line(ui, error, p.error));
        return;
    }
    if let Some((status, color)) = notable_status(listing, entry, p) {
        a11y::live(&line(ui, status, color));
    }
    if !entry.verified {
        line(ui, "Modified since creation.", p.warn);
    }
}

// Summarised or not is what the row's button says already.
fn notable_status(
    listing: &Listing,
    entry: &sessions::Entry,
    p: &theme::Palette,
) -> Option<(&'static str, Color32)> {
    let color = if listing.waiting(entry) {
        p.accent
    } else if entry.summary {
        return None;
    } else if entry.failed {
        p.warn
    } else if entry.declined {
        p.muted
    } else {
        return None;
    };
    Some((listing.status(entry), color))
}

/// A row's whole title, its details, where the bundle is and whether it was
/// changed, without leaving the list.
fn session_hover_preview(response: egui::Response, entry: &sessions::Entry, name: &str) {
    let mut facts = vec![entry.when()];
    facts.extend(entry.facts());
    let details = facts.join(" · ");
    let bundle = entry.path.display().to_string();
    let note = entry
        .error
        .clone()
        .or_else(|| (!entry.verified).then(|| "Modified since creation.".to_owned()));
    widgets::hover_card(response, name, move |ui| {
        let p = theme::palette(ui.ctx());
        widgets::small(ui, &details);
        ui.add(
            egui::Label::new(RichText::new(&bundle).monospace().size(11.5).color(p.muted)).wrap(),
        );
        if let Some(text) = &note {
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(p.warn)).wrap());
        }
    });
}
