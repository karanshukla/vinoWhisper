use super::*;

impl SettingsWindow {
    // Present until its status says otherwise, as setup leaves it.
    pub(super) fn whisper_present(&self) -> bool {
        let state = crate::lock(&self.whisper_model);
        !matches!(&state.status, Some(Ok(status)) if !status.present)
    }

    // What a deleted model hands over to, if anything else is on disk.
    fn next_model(&self, gone: SpeechModel) -> Option<SpeechModel> {
        [
            SpeechModel::Whisper,
            SpeechModel::Cohere,
            SpeechModel::Canary,
        ]
        .into_iter()
        .find(|model| *model != gone && self.installed(*model))
    }

    pub(super) fn installed(&self, model: SpeechModel) -> bool {
        self.prebuilt(model)
            .map_or_else(|| self.whisper_present(), Prebuilt::present)
    }

    pub(super) fn prebuilt(&self, model: SpeechModel) -> Option<&Prebuilt> {
        self.prebuilt.iter().find(|p| p.model == model)
    }

    pub(super) fn prebuilt_mut(&mut self, model: SpeechModel) -> Option<&mut Prebuilt> {
        self.prebuilt.iter_mut().find(|p| p.model == model)
    }

    // (pinned by `window::tests::deleting_the_canary_in_use_goes_back_to_whisper`,
    // `window::tests::deleting_the_last_model_says_everything_stays_off`)
    pub(super) fn forget_prebuilt(&mut self, model: SpeechModel) -> bool {
        if self.speech.model != model {
            return false;
        }
        let next = self.next_model(model);
        self.speech = Speech {
            model: next.unwrap_or_default(),
            ..self.speech
        }
        .normalised();
        let name = short_name(model);
        self.speech_note = Some(match next {
            Some(next) => format!("Deleted {name}. Switched to {}.", short_name(next)),
            None => format!("Deleted {name}. No speech model is installed. Download one below."),
        });
        true
    }

    // Whether the speech model changed (pinned by
    // `window::tests::a_canary_delete_that_failed_leaves_canary_the_speech_model`).
    pub(super) fn settle_prebuilt_deletes(&mut self) -> bool {
        let mut gone = None;
        for prebuilt in &mut self.prebuilt {
            let state = crate::lock(&prebuilt.state);
            if !prebuilt.delete_pending || state.busy {
                continue;
            }
            prebuilt.delete_pending = false;
            if matches!(&state.status, Some(Ok(status)) if !status.present) {
                gone = gone.or(Some(prebuilt.model).filter(|m| *m == self.speech.model));
            }
        }
        gone.is_some_and(|model| self.forget_prebuilt(model))
    }

    pub(super) fn settle_whisper_delete(&mut self, state: &ModelState) {
        if !self.whisper_delete_pending || state.busy {
            return;
        }
        self.whisper_delete_pending = false;
        // (pinned by `window::tests::a_whisper_delete_that_failed_changes_nothing_on_the_page`)
        if matches!(&state.status, Some(Ok(status)) if !status.present) {
            self.forget_whisper();
        }
    }

    // (pinned by `window::tests::forgetting_whisper_in_use_leaves_a_note`)
    pub(super) fn forget_whisper(&mut self) {
        self.multilingual = false;
        if self.speech.model == SpeechModel::Whisper {
            self.speech_note = Some(
                "Deleted Whisper. Captions and dictation are off until you pick or download another \
                 model."
                    .into(),
            );
        }
    }

    pub(super) fn model_state(&self, tool: Tool) -> Arc<Mutex<ModelState>> {
        let state = match tool {
            Tool::Cleanup => &self.model,
            Tool::Speech(model) => self
                .prebuilt(model)
                .map_or(&self.whisper_model, |prebuilt| &prebuilt.state),
        };
        Arc::clone(state)
    }

    pub(super) fn refresh_model(&self, ctx: &egui::Context, tool: Tool) {
        let model = self.model_state(tool);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let status = model::status(tool);
            crate::lock(&model).status = Some(status);
            ctx.request_repaint();
        });
    }

    pub(super) fn run_model(&self, ctx: &egui::Context, tool: Tool, action: &'static str) {
        let model = self.model_state(tool);
        let ctx = ctx.clone();
        {
            let mut state = crate::lock(&model);
            state.busy = true;
            state.error.clear();
            if action == "fetch" {
                state.fetching = Some((0, 0));
            }
        }
        std::thread::spawn(move || {
            let result = model::run(tool, action, |line| {
                if let Line::Progress { done, total } = line {
                    crate::lock(&model).fetching = Some((done, total));
                    ctx.request_repaint();
                }
            });
            let status = model::status(tool);
            let mut state = crate::lock(&model);
            state.busy = false;
            state.fetching = None;
            state.error = result.err().unwrap_or_default();
            state.status = Some(status);
            drop(state);
            ctx.request_repaint();
        });
    }

    pub(super) fn model_rows(
        &mut self,
        ui: &mut egui::Ui,
        tool: Tool,
        status: &Status,
        state: &ModelState,
    ) {
        let p = theme::palette(ui.ctx());
        let mut confirm = match tool {
            Tool::Cleanup => self.confirm_delete,
            Tool::Speech(model) => self.prebuilt(model).is_some_and(|p| p.confirm_delete),
        };
        let on_disk = model::size(status.bytes + status.cache_bytes);
        widgets::group_label(ui, &status.label);
        widgets::group(ui, |ui| {
            let help = match (tool, confirm) {
                (Tool::Cleanup, false) => String::new(),
                (Tool::Cleanup, true) => format!(
                    "Deletes the model and cache ({on_disk}). Dictation won't be cleaned up until \
                     you download it again."
                ),
                (Tool::Speech(model), false) => publisher(model).to_owned(),
                (Tool::Speech(model), true) => {
                    let name = short_name(model);
                    if self.speech.model != model {
                        format!("Deletes {name} ({on_disk}).")
                    } else if let Some(next) = self.next_model(model) {
                        format!(
                            "Deletes {name} ({on_disk}) and switches to {}.",
                            short_name(next)
                        )
                    } else {
                        format!(
                            "Deletes {name} ({on_disk}). Captions and dictation will stop until \
                             you download a model."
                        )
                    }
                }
            };
            let row = Row::new("Download").help(&help);
            let row = if confirm {
                row.tint(p.error_tint).tone(Tone::Error)
            } else {
                row
            };
            row.show(ui, |ui, _| {
                if confirm {
                    if ui
                        .add(Button::destructive("Delete model").small())
                        .clicked()
                    {
                        confirm = false;
                        if let Tool::Speech(model) = tool
                            && let Some(prebuilt) = self.prebuilt_mut(model)
                        {
                            prebuilt.delete_pending = true;
                        }
                        self.run_model(ui.ctx(), tool, "delete");
                    }
                    if ui.add(Button::ghost("Cancel").small()).clicked() {
                        confirm = false;
                    }
                    return;
                }
                let deletable = status.present && !state.busy;
                if a11y::for_what(
                    ui.add_enabled(deletable, Button::secondary("Delete…")),
                    &status.label,
                )
                .clicked()
                {
                    confirm = true;
                }
                let label = if status.present { "Verify" } else { "Download" };
                let button = if status.present {
                    Button::secondary(label)
                } else if matches!(tool, Tool::Speech(_)) {
                    Button::tonal(label)
                } else {
                    Button::primary(label)
                };
                if a11y::for_what(ui.add_enabled(!state.busy, button), &status.label).clicked() {
                    confirm = false;
                    self.run_model(ui.ctx(), tool, "fetch");
                }
                let shown = if let Some((done, total)) = state.fetching {
                    let fraction = done as f32 / total.max(1) as f32;
                    let text = if total == 0 {
                        "Starting…".to_owned()
                    } else {
                        format!("{} of {}", model::size(done), model::size(total))
                    };
                    let shown = widgets::small(ui, text);
                    widgets::progress(ui, fraction, 120.0);
                    shown
                } else if state.busy {
                    widgets::chip(ui, ChipKind::Neutral, "Deleting…")
                } else if status.present {
                    widgets::chip(
                        ui,
                        ChipKind::Ok,
                        &format!("Downloaded, {}", model::size(status.bytes)),
                    )
                } else {
                    widgets::chip(
                        ui,
                        ChipKind::Warn,
                        &format!("Not downloaded ({})", model::size(status.download_bytes)),
                    )
                };
                a11y::live(&shown);
            });
            if !state.error.is_empty() {
                Row::new("Last error")
                    .help(&state.error)
                    .tone(Tone::Error)
                    .show(ui, |_, _| {});
            }
            if tool != Tool::Cleanup {
                return;
            }
            Row::new("Compiled cache")
                .help("Removed when you delete the model.")
                .show(ui, |ui, _| {
                    ui.label(model::size(status.cache_bytes));
                });
        });
        match tool {
            Tool::Cleanup => self.confirm_delete = confirm,
            Tool::Speech(model) => {
                if let Some(prebuilt) = self.prebuilt_mut(model) {
                    prebuilt.confirm_delete = confirm;
                }
            }
        }
    }

    // No fetch: vinowhisper-setup exports Whisper.
    pub(super) fn whisper_rows(&mut self, ui: &mut egui::Ui, status: &Status, state: &ModelState) {
        let p = theme::palette(ui.ctx());
        let in_use = self.speech.model == SpeechModel::Whisper;
        let all = model::size(status.bytes + status.source_bytes);
        widgets::group_label(ui, &status.label);
        widgets::group(ui, |ui| {
            let confirm = self.confirm_delete_whisper;
            let help = match (confirm, in_use) {
                (false, _) if status.present => String::new(),
                (false, _) => "Export with vinowhisper-setup --model whisper-small.".to_owned(),
                (true, true) => format!(
                    "Deletes Whisper exports and source ({all}). Captions and dictation will stop \
                     until you pick or download another model."
                ),
                (true, false) => format!(
                    "Deletes Whisper exports and source ({all}). {} will keep running.",
                    short_name(self.speech.model)
                ),
            };
            let row = Row::new("Exported model").help(&help);
            let row = if confirm {
                row.tint(p.error_tint).tone(Tone::Error)
            } else {
                row
            };
            row.show(ui, |ui, _| {
                if confirm {
                    if ui
                        .add(Button::destructive("Delete Whisper").small())
                        .clicked()
                    {
                        self.confirm_delete_whisper = false;
                        self.confirm_delete_source = false;
                        self.whisper_delete_pending = true;
                        self.run_model(ui.ctx(), Tool::Speech(SpeechModel::Whisper), "delete");
                    }
                    if ui.add(Button::ghost("Cancel").small()).clicked() {
                        self.confirm_delete_whisper = false;
                    }
                    return;
                }
                let deletable = (status.present || status.source_bytes > 0) && !state.busy;
                if a11y::for_what(
                    ui.add_enabled(deletable, Button::secondary("Delete…")),
                    &status.label,
                )
                .clicked()
                {
                    self.confirm_delete_whisper = true;
                    self.confirm_delete_source = false;
                }
                let shown = if state.busy {
                    widgets::chip(ui, ChipKind::Neutral, "Deleting…")
                } else if status.present {
                    widgets::chip(
                        ui,
                        ChipKind::Ok,
                        &format!("On disk, {}", model::size(status.bytes)),
                    )
                } else {
                    widgets::chip(ui, ChipKind::Warn, "Not exported")
                };
                a11y::live(&shown);
            });
            if status.source_bytes > 0 {
                let confirm = self.confirm_delete_source;
                let size = model::size(status.source_bytes);
                let help = if confirm {
                    format!(
                        "Deletes the {size} source files. Captions and dictation will keep \
                         working."
                    )
                } else {
                    "Original files used to build the export. Safe to delete.".to_owned()
                };
                let row = Row::new("Source download").help(&help);
                let row = if confirm {
                    row.tint(p.error_tint).tone(Tone::Error)
                } else {
                    row
                };
                row.show(ui, |ui, _| {
                    if confirm {
                        if ui
                            .add(Button::destructive("Delete source").small())
                            .clicked()
                        {
                            self.confirm_delete_source = false;
                            self.run_model(
                                ui.ctx(),
                                Tool::Speech(SpeechModel::Whisper),
                                "delete-source",
                            );
                        }
                        if ui.add(Button::ghost("Cancel").small()).clicked() {
                            self.confirm_delete_source = false;
                        }
                        return;
                    }
                    if a11y::for_what(
                        ui.add_enabled(!state.busy, Button::secondary("Delete…")),
                        "Whisper source download",
                    )
                    .clicked()
                    {
                        self.confirm_delete_source = true;
                        self.confirm_delete_whisper = false;
                    }
                    ui.label(size);
                });
            }
            if !state.error.is_empty() {
                Row::new("Last error")
                    .help(&state.error)
                    .tone(Tone::Error)
                    .show(ui, |_, _| {});
            }
        });
    }
}
