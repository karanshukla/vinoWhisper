use super::list::{TILE, TILE_GAP};
use super::*;

impl SessionsWindow {
    pub(super) fn import(&self, ctx: &egui::Context) {
        let state = Arc::clone(&self.state);
        {
            let mut state = state.lock().unwrap();
            if state.import.is_some() {
                return;
            }
            state.import = Some(Import::default());
            state.imported = None;
            state.import_warnings.clear();
        }
        let importer = Arc::clone(&self.importer);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = importer(&mut |event| {
                let mut locked = state.lock().unwrap();
                if let Some(import) = locked.import.as_mut() {
                    match event {
                        ImportEvent::Chosen(name) => import.name = name,
                        ImportEvent::Started { pid } => import.pid = Some(pid),
                        ImportEvent::OutputEnded => import.pid = None,
                        ImportEvent::Progress {
                            position_s,
                            duration_s,
                            finding_speakers,
                        } => {
                            import.position_s = position_s;
                            import.duration_s = duration_s;
                            import.finding_speakers = finding_speakers;
                            import.labels_speakers |= finding_speakers;
                        }
                        ImportEvent::Warning(what) => import.warnings.push(what),
                        ImportEvent::Done(_) | ImportEvent::Failed(_) => {}
                    }
                }
                drop(locked);
                ctx.request_repaint();
            });
            let mut locked = state.lock().unwrap();
            let import = locked.import.take().unwrap_or_default();
            let cancelled = import.cancelled;
            locked.import_warnings = import.warnings;
            locked.imported = match result {
                Ok(Some(path)) => Some(Ok(path)),
                // (pinned by `sessions_window::tests::a_failed_import_says_why_and_a_closed_dialog_says_nothing`,
                // `sessions_window::tests::cancel_marks_the_import_and_its_ending_is_not_reported_as_a_failure`)
                Ok(None) => None,
                Err(_) if cancelled => None,
                Err(why) => Some(Err(why)),
            };
            locked.relist = matches!(locked.imported, Some(Ok(_)));
            drop(locked);
            ctx.request_repaint();
        });
    }

    pub(super) fn cancel_import(&self) {
        let mut state = self.state.lock().unwrap();
        if let Some(import) = state.import.as_mut() {
            import.cancelled = true;
            if let Some(pid) = import.pid {
                sessions::cancel_import(pid);
            }
        }
    }

    pub(super) fn import_notice(&self, ui: &mut egui::Ui, state: &SessionsState) {
        if let Some(import) = &state.import {
            ui.add_space(12.0);
            if import.name.is_empty() {
                a11y::live(&widgets::small(ui, "Waiting for file dialog…"));
                return;
            }
            let cancel = under_way(ui, import);
            if cancel {
                self.cancel_import();
            }
            return;
        }
        let Some(result) = &state.imported else {
            return;
        };
        let dismissed = match result {
            Ok(path) => {
                ui.add_space(12.0);
                widgets::banner(
                    ui,
                    Tone::Info,
                    "Imported and queued for summarisation.",
                    |ui| {
                        let dismissed = ui.add(Button::ghost("Dismiss").small()).clicked();
                        let read = ui.add(Button::secondary("Transcript").small());
                        if a11y::for_what(read, "of the import").clicked() {
                            self.open(
                                ui.ctx(),
                                Target {
                                    path: path.clone(),
                                    part: Part::Transcript,
                                    at_s: None,
                                },
                            );
                        }
                        dismissed
                    },
                )
            }
            Err(why) => widgets::toast(ui.ctx(), Tone::Error, &format!("Import failed: {why}")),
        };
        let mut warned = false;
        for warning in &state.import_warnings {
            ui.add_space(8.0);
            warned |= widgets::banner(ui, Tone::Warn, &format!("Import note: {warning}."), |ui| {
                ui.add(Button::ghost("Dismiss").small()).clicked()
            });
        }
        if dismissed || warned {
            let mut state = self.state.lock().unwrap();
            if dismissed {
                state.imported = None;
            }
            state.import_warnings.clear();
        }
    }
}

fn under_way(ui: &mut egui::Ui, import: &Import) -> bool {
    widgets::card(ui, |ui| {
        let cancel = ui
            .horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let cancel = ui
                        .add_enabled(!import.cancelled, Button::ghost("Cancel").small())
                        .clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        widgets::file_tile(ui, Icon::Waveform, TILE);
                        ui.add_space(TILE_GAP - ui.spacing().item_spacing.x);
                        ui.vertical(|ui| import_text(ui, import));
                    });
                    cancel
                })
                .inner
            })
            .inner;
        if let Some(total) = import.duration_s.filter(|total| *total > 0.0) {
            ui.add_space(10.0);
            let width = ui.available_width();
            widgets::progress(ui, (import.position_s / total) as f32, width);
        }
        cancel
    })
}

fn import_text(ui: &mut egui::Ui, import: &Import) {
    ui.spacing_mut().item_spacing.y = 2.0;
    let name = RichText::new(&import.name).family(theme::semibold());
    ui.add(egui::Label::new(name).truncate())
        .on_hover_text(&import.name);
    // Wrapped, so a narrow window puts the time on a line of its own.
    ui.horizontal_wrapped(|ui| {
        // Apart from the time, or a screen reader would read out every tick.
        a11y::live(&widgets::small(ui, stage(import)));
        if let Some(time) = time_through(import) {
            let p = theme::palette(ui.ctx());
            let time = RichText::new(time).size(12.5).color(p.muted);
            ui.add(egui::Label::new(time).extend());
        }
    });
}

fn stage(import: &Import) -> &'static str {
    match import {
        Import {
            cancelled: true, ..
        } => "Stopping…",
        Import {
            finding_speakers: true,
            ..
        } => "Step 1 of 2: finding speakers",
        Import {
            labels_speakers: true,
            ..
        } => "Step 2 of 2: transcribing",
        Import { position_s, .. } if *position_s > 0.0 => "Transcribing",
        _ => "Starting…",
    }
}

fn time_through(import: &Import) -> Option<String> {
    if import.cancelled || import.position_s <= 0.0 {
        return None;
    }
    let at = sessions::stamp(import.position_s as u64);
    Some(match import.duration_s {
        Some(total) => format!("{at} of {}", sessions::stamp(total as u64)),
        None => format!("{at} done"),
    })
}
