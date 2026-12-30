use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vino_ui::a11y;
use vino_ui::eframe::egui::{self, Align, Layout, Margin, RichText};
use vino_ui::icons::Icon;
use vino_ui::theme;
use vino_ui::widgets::{self, Button, ChipKind, Column, Row, Tone};

use crate::forward::{self, Shortcuts};
use crate::model::{self, Line, ModelState, Status, Tool};
use crate::sessions;
use vinowhisper_settings::{
    Cleanup, CleanupMode, Device, EchoCancel, Language, Position, Server, Settings, Source, Speech,
    SpeechModel, Summaries, Task, TextSize, multilingual_installed, vocabulary,
};

mod appearance_page;
mod captions_page;
mod cleanup_page;
mod controls;
mod dictation_page;
mod general_page;
mod labels;
mod models;
mod sessions_page;
mod shortcuts_page;
mod speech_page;

use controls::{COMBO_WIDTH, combo, number, segmented};
use labels::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Shortcuts,
    Captions,
    Speech,
    Dictation,
    Cleanup,
    Sessions,
    General,
    Appearance,
    About,
}

impl Page {
    const ALL: [Page; 9] = [
        Page::Shortcuts,
        Page::Captions,
        Page::Speech,
        Page::Dictation,
        Page::Cleanup,
        Page::Sessions,
        Page::General,
        Page::Appearance,
        Page::About,
    ];

    const MAIN: [Page; 7] = [
        Page::Shortcuts,
        Page::Captions,
        Page::Speech,
        Page::Dictation,
        Page::Cleanup,
        Page::Sessions,
        Page::General,
    ];

    const FOOT: [Page; 2] = [Page::Appearance, Page::About];

    fn parse(name: &str) -> Option<Page> {
        Page::ALL
            .into_iter()
            .find(|page| page.title().eq_ignore_ascii_case(name))
    }

    fn beta(self) -> bool {
        self == Page::Cleanup
    }

    fn title(self) -> &'static str {
        match self {
            Page::Shortcuts => "Shortcuts",
            Page::Captions => "Captions",
            Page::Speech => "Speech",
            Page::Dictation => "Dictation",
            Page::Cleanup => "Cleanup",
            Page::Sessions => "Sessions",
            Page::General => "General",
            Page::Appearance => "Appearance",
            Page::About => vino_ui::about::TITLE,
        }
    }

    fn max_width(self) -> f32 {
        match self {
            Page::Shortcuts | Page::Appearance | Page::About => widgets::CONTENT_MAX,
            Page::Captions
            | Page::Speech
            | Page::Dictation
            | Page::Cleanup
            | Page::Sessions
            | Page::General => widgets::WIDE_MAX,
        }
    }

    fn icon(self) -> Icon {
        match self {
            Page::Shortcuts => Icon::Keyboard,
            Page::Captions => Icon::Captions,
            Page::Speech => Icon::Voice,
            Page::Dictation => Icon::Mic,
            Page::Cleanup => Icon::Cleanup,
            Page::Sessions => Icon::Sessions,
            Page::General => Icon::Settings,
            Page::Appearance => Icon::Palette,
            Page::About => Icon::Info,
        }
    }
}

struct Prebuilt {
    model: SpeechModel,
    state: Arc<Mutex<ModelState>>,
    confirm_delete: bool,
    // (pinned by `tests::a_canary_delete_switches_to_whisper_once_the_status_says_it_is_gone`,
    // `tests::a_canary_delete_that_failed_leaves_canary_the_speech_model`)
    delete_pending: bool,
    // What the disk said at startup, until the status arrives.
    installed: bool,
}

impl Prebuilt {
    fn new(model: SpeechModel) -> Self {
        Prebuilt {
            model,
            state: Arc::new(Mutex::new(ModelState::default())),
            confirm_delete: false,
            delete_pending: false,
            installed: false,
        }
    }

    fn present(&self) -> bool {
        match &crate::lock(&self.state).status {
            Some(Ok(status)) => status.present,
            _ => self.installed,
        }
    }
}

struct SettingsWindow {
    page: Page,
    settings: Settings,
    speech: Speech,
    server: Server,
    server_dirty: bool,
    cleanup: Cleanup,
    cleanup_dirty: bool,
    model: Arc<Mutex<ModelState>>,
    confirm_delete: bool,
    prebuilt: [Prebuilt; SpeechModel::PREBUILT.len()],
    whisper_model: Arc<Mutex<ModelState>>,
    confirm_delete_whisper: bool,
    confirm_delete_source: bool,
    // (pinned by `tests::a_whisper_delete_takes_effect_once_the_status_says_it_is_gone`,
    // `tests::a_whisper_delete_that_failed_changes_nothing_on_the_page`)
    whisper_delete_pending: bool,
    multilingual: bool,
    focused: bool,
    kde_header: Option<theme::KdeHeader>,
    app_title_bar: bool,
    // (pinned by `tests::the_desktop_text_scale_sets_zoom_but_keeps_a_later_ctrl_plus`)
    text_scale: Option<f32>,
    shortcuts: Arc<Mutex<Shortcuts>>,
    last_page_shown: Option<Page>,
    refused: Arc<Mutex<Option<String>>>,
    // What Auto would do on this output, asked of vinowhisper-caption.
    notice: Option<String>,
    // (pinned by `tests::a_model_switch_that_drops_the_language_says_so`)
    speech_note: Option<String>,
    summaries: Summaries,
    summaries_dirty: bool,
    settings_dirty: bool,
    // The server reads it per dictation, so each add and remove writes it (pinned by
    // `tests::a_term_typed_into_the_vocabulary_is_written_to_the_file_and_listed`).
    vocabulary_path: PathBuf,
    vocabulary: Vec<String>,
    new_term: String,
    vocabulary_error: Option<String>,
    apps_data: PathBuf,
    in_app_menu: bool,
    app_menu_error: Option<String>,
    model_ready: Arc<Mutex<Option<bool>>>,
    updater: vino_ui::update::Updater,
}

fn updater() -> vino_ui::update::Updater {
    let updater = vino_ui::update::Updater::new(
        vino_ui::App::Whisper,
        vinowhisper_settings::version::VERSION,
    );
    match vinowhisper_settings::upgrade::upgrade() {
        Some(upgrade) if upgrade.asks_for_password => {
            updater.with_command(upgrade.command).asking_for_password()
        }
        Some(upgrade) => updater.with_command(upgrade.command),
        None => updater,
    }
}

impl SettingsWindow {
    fn new(page: Option<Page>) -> Self {
        let mut window = Self::with(page, Settings::load(), Speech::load(), Cleanup::load());
        window.server = Server::load();
        window.summaries = Summaries::load();
        window.vocabulary_path = vocabulary::path();
        window.vocabulary = vocabulary::load_from(&window.vocabulary_path);
        window.in_app_menu = vinowhisper_settings::sessions_entry_shown_in(&window.apps_data);
        window.multilingual = multilingual_installed();
        for prebuilt in &mut window.prebuilt {
            prebuilt.installed = prebuilt.model.installed();
        }
        window.kde_header = theme::kde_header();
        window
    }

    fn follow_text_scale(&mut self, ctx: &egui::Context, scale: Option<f32>) {
        if scale != self.text_scale {
            self.text_scale = scale;
            ctx.set_zoom_factor(scale.unwrap_or(1.0));
        }
    }

    fn with(page: Option<Page>, settings: Settings, speech: Speech, cleanup: Cleanup) -> Self {
        SettingsWindow {
            page: page.unwrap_or(Page::Shortcuts),
            settings,
            speech,
            server: Server::default(),
            server_dirty: false,
            cleanup,
            cleanup_dirty: false,
            model: Arc::new(Mutex::new(ModelState::default())),
            confirm_delete: false,
            prebuilt: SpeechModel::PREBUILT.map(Prebuilt::new),
            whisper_model: Arc::new(Mutex::new(ModelState::default())),
            confirm_delete_whisper: false,
            confirm_delete_source: false,
            whisper_delete_pending: false,
            multilingual: false,
            focused: true,
            kde_header: None,
            app_title_bar: false,
            text_scale: None,
            shortcuts: Arc::new(Mutex::new(Shortcuts::Asking)),
            last_page_shown: None,
            refused: Arc::new(Mutex::new(None)),
            notice: None,
            speech_note: None,
            summaries: Summaries::default(),
            apps_data: vinowhisper_settings::apps_data_home(),
            in_app_menu: false,
            app_menu_error: None,
            summaries_dirty: false,
            settings_dirty: false,
            vocabulary_path: PathBuf::new(),
            vocabulary: Vec::new(),
            new_term: String::new(),
            vocabulary_error: None,
            model_ready: Arc::new(Mutex::new(None)),
            updater: updater(),
        }
    }
}

fn tab_name(page: Page) -> String {
    if page.beta() {
        format!("{} (beta)", page.title())
    } else {
        page.title().to_owned()
    }
}

impl vino_ui::eframe::App for SettingsWindow {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        vino_ui::input::faster_touchpad(raw);
    }

    fn on_exit(&mut self, _gl: Option<&vino_ui::eframe::glow::Context>) {
        if self.server_dirty {
            self.server.save();
        }
        if self.cleanup_dirty {
            self.cleanup.save();
        }
        if self.summaries_dirty {
            self.summaries.save();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut vino_ui::eframe::Frame) {
        let ctx = &ui.ctx().clone();
        let focused = ctx.input(|input| input.focused);
        let regained = focused && !self.focused;
        if regained {
            self.catch_up_with_desktop(ctx);
        }
        self.focused = focused;
        self.refresh_the_page_shown(ctx, regained);
        if let Some(reason) = crate::lock(&self.refused).take() {
            // The tray put the file back.
            self.speech = Speech::load();
            self.server = Server::load();
            self.notice = Some(reason);
        }
        let saved = self.show(ui);
        if self.app_title_bar {
            vino_ui::window::edges(ui);
        }
        self.save_changed(ctx, saved);
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Saved {
    settings: bool,
    speech: bool,
}

impl SettingsWindow {
    // Theme, header and text scale may have changed while the window was in the background.
    fn catch_up_with_desktop(&mut self, ctx: &egui::Context) {
        theme::follow_desktop(ctx);
        self.kde_header = theme::kde_header();
        self.follow_text_scale(ctx, theme::desktop_text_scale());
    }

    fn refresh_the_page_shown(&mut self, ctx: &egui::Context, regained: bool) {
        let (current, last) = (self.page, self.last_page_shown);
        let arrived = |page| current == page && last != Some(page);
        // Any first page asks the tray: its state names the chip in the sidebar.
        if last.is_none() || arrived(Page::Shortcuts) || (regained && current == Page::Shortcuts) {
            self.ask_shortcuts(ctx, Duration::ZERO);
        }
        if arrived(Page::Cleanup) {
            self.refresh_model(ctx, Tool::Cleanup);
        }
        if arrived(Page::Speech) {
            for model in SpeechModel::ALL {
                self.refresh_model(ctx, Tool::Speech(model));
            }
        }
        if arrived(Page::Sessions) || (regained && current == Page::Sessions) {
            self.refresh_model_ready(ctx);
        }
        self.last_page_shown = Some(self.page);
    }

    fn save_changed(&mut self, ctx: &egui::Context, saved: Saved) {
        if self.server_dirty {
            self.server_dirty = false;
            self.server.save();
            self.notice = None;
            self.reload_speech(ctx);
        }
        if self.cleanup_dirty {
            self.cleanup_dirty = false;
            self.cleanup.save();
        }
        if self.summaries_dirty {
            self.summaries_dirty = false;
            self.summaries.save();
        }
        if saved.settings {
            self.settings.save();
            forward::reload_tray(|_| {});
        }
        if saved.speech {
            self.speech.save();
            self.notice = None;
            self.reload_speech(ctx);
        }
    }

    // The tray restarts the server, or says why it won't while dictating.
    fn reload_speech(&self, ctx: &egui::Context) {
        let refused = Arc::clone(&self.refused);
        let ctx = ctx.clone();
        forward::reload_tray(move |reason| {
            *crate::lock(&refused) = Some(reason);
            ctx.request_repaint();
        });
    }
}

impl SettingsWindow {
    // Draws and says which files changed; `ui` saves them, so tests can drive this alone.
    fn show(&mut self, ui: &mut egui::Ui) -> Saved {
        let ctx = &ui.ctx().clone();
        ctx.accesskit_node_builder(egui::accesskit_root_id(), |node| node.set_label(TITLE));
        let p = theme::palette(ctx);
        let header = theme::header(ctx, self.kde_header.as_ref(), self.focused);
        let window = ctx.content_rect().width();
        let wide = window >= widgets::SIDEBAR_FROM;
        let mut saved = Saved::default();
        // The installer restarts the tray and the server: a running tray does it when idle.
        let install = self.settings.auto_update
            && matches!(&*crate::lock(&self.shortcuts), Shortcuts::Stopped);
        vino_ui::about::remind(
            ctx,
            &mut self.updater,
            self.settings.update_reminders,
            install,
        );
        let tray = match &*crate::lock(&self.shortcuts) {
            Shortcuts::Stopped => Some((ChipKind::Warn, "Tray not running")),
            Shortcuts::Bound { .. } | Shortcuts::Unavailable => {
                Some((ChipKind::Neutral, "Running in the tray"))
            }
            Shortcuts::Asking | Shortcuts::Pending | Shortcuts::Unknown(_) => None,
        };

        if wide {
            egui::Panel::left("pages")
                .resizable(false)
                .show_separator_line(false)
                .exact_size(widgets::sidebar_width(window))
                .frame(widgets::sidebar_frame(p))
                .show(ui, |ui| {
                    egui::Panel::bottom("sidebar-foot")
                        .show_separator_line(false)
                        .frame(egui::Frame::NONE.inner_margin(Margin {
                            top: 8,
                            ..Margin::ZERO
                        }))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let (_, rule_rect) =
                                ui.allocate_space(egui::vec2(ui.available_width(), 1.0));
                            ui.painter().hline(
                                rule_rect.x_range(),
                                rule_rect.center().y,
                                egui::Stroke::new(1.0_f32, p.rule),
                            );
                            ui.add_space(6.0);
                            a11y::tab_list(ui, "App");
                            for page in Page::FOOT {
                                if widgets::nav_item(
                                    ui,
                                    page.icon(),
                                    page.title(),
                                    &tab_name(page),
                                    self.page == page,
                                    match page {
                                        Page::About => self.updater.available(),
                                        page => page.beta().then_some("Beta"),
                                    },
                                )
                                .clicked()
                                {
                                    self.page = page;
                                }
                            }
                        });
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let brand = ui
                        .scope(|ui| {
                            ui.style_mut().interaction.selectable_labels = false;
                            widgets::sidebar_brand(
                                ui,
                                Some(vino_ui::logo::whisper),
                                "vinoWhisper",
                                "Settings",
                            );
                        })
                        .response
                        .rect;
                    if self.app_title_bar {
                        // Down to the brand's bottom, so its name drags the window.
                        let clip = ui.clip_rect();
                        vino_ui::window::drag(
                            ui,
                            egui::Rect::from_x_y_ranges(
                                clip.x_range(),
                                clip.top()..=brand.bottom(),
                            ),
                            "brand",
                        );
                    }
                    if let Some((kind, text)) = tray {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.add_space(4.0);
                            a11y::live(&widgets::chip(ui, kind, text));
                        });
                        ui.add_space(10.0);
                    } else {
                        ui.add_space(14.0);
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("sidebar-nav")
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            a11y::tab_list(ui, "Pages");
                            for page in Page::MAIN {
                                if widgets::nav_item(
                                    ui,
                                    page.icon(),
                                    page.title(),
                                    &tab_name(page),
                                    self.page == page,
                                    match page {
                                        Page::About => self.updater.available(),
                                        page => page.beta().then_some("Beta"),
                                    },
                                )
                                .clicked()
                                {
                                    self.page = page;
                                }
                            }
                        });
                    widgets::panel_rule(ui, widgets::Edge::Left);
                });
        } else {
            let inset = widgets::content_inset(window) as i8;
            egui::Panel::top("header")
                .show_separator_line(false)
                .frame(widgets::header_frame(header, p).inner_margin(egui::Margin {
                    left: inset,
                    right: inset,
                    top: 8,
                    bottom: 0,
                }))
                .show(ui, |ui| {
                    if self.app_title_bar {
                        vino_ui::window::drag(ui, ui.clip_rect(), "header");
                    }
                    ui.horizontal(|ui| {
                        vino_ui::logo::whisper(ui, 22.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new("vinoWhisper")
                                    .size(15.0)
                                    .family(theme::bold())
                                    .color(header.text),
                            )
                            .selectable(false),
                        );
                        if self.app_title_bar {
                            vino_ui::window::controls(ui);
                        }
                    });
                    // (pinned by `tests::large_text_keeps_every_control_inside_the_window`)
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(18.0, 0.0);
                        a11y::tab_list(ui, "Pages");
                        for page in Page::ALL {
                            if widgets::tab(ui, &tab_name(page), self.page == page, true, header)
                                .clicked()
                            {
                                self.page = page;
                            }
                        }
                    });
                });
        }

        let bar = wide && self.app_title_bar;
        let page = self.page;
        let title = |ui: &mut egui::Ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            widgets::title(ui, page.title());
            if page.beta() {
                let tag = widgets::tag(ui, Tone::Warn, "Beta");
                a11y::decorative(ui, tag.id);
            }
        };
        if bar {
            vino_ui::window::bar(ui, widgets::page_inset(window), title, |_| {});
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(p.bg)
                    // No right margin: the scroll bar belongs on the window's edge.
                    .inner_margin(egui::Margin {
                        left: widgets::content_inset(window) as i8,
                        right: 0,
                        top: match (wide, bar) {
                            // Plus the bar's own padding: 15 from title to content, as below.
                            (_, true) => 2,
                            (true, false) => 20,
                            (false, false) => 12,
                        },
                        bottom: 0,
                    }),
            )
            .show(ui, |ui| {
                widgets::page_scroll(ui, self.page.title(), self.page.max_width(), |ui| {
                    if !bar {
                        ui.horizontal(title);
                    }
                    match self.page {
                        Page::Shortcuts => self.shortcuts(ui),
                        Page::Captions => saved.settings = self.captions(ui),
                        Page::Speech => saved.speech = self.speech(ui),
                        Page::Dictation => self.dictation(ui),
                        Page::Cleanup => self.cleanup(ui),
                        Page::Sessions => self.sessions(ui),
                        Page::General => saved.settings = self.general(ui),
                        Page::Appearance => saved.settings = self.appearance(ui),
                        Page::About => vino_ui::about::page_with_updates(ui, &mut self.updater),
                    }
                });
            });
        saved.settings |= std::mem::take(&mut self.settings_dirty);
        saved
    }
}

const TITLE: &str = "vinoWhisper settings";

pub fn run(app_id: &str, page: Option<&str>) -> ExitCode {
    let page = page.and_then(Page::parse);
    let settings = Settings::load();
    let app_title_bar = vino_ui::window::app_title_bar_unless(settings.system_title_bar);
    let options = vino_ui::eframe::NativeOptions {
        viewport: vino_ui::window::viewport(
            egui::ViewportBuilder::default()
                .with_title(TITLE)
                .with_app_id(app_id)
                .with_inner_size([820.0, 680.0])
                .with_min_inner_size([340.0, 320.0]),
            app_title_bar,
        ),
        // A swap with vsync waits on a frame callback KWin holds back, and pings go unanswered
        // (docs/tray.md).
        glow_options: vino_ui::eframe::egui_glow::GlowConfiguration {
            vsync: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let result = vino_ui::eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            theme::use_mode(&cc.egui_ctx, theme::ThemeMode::parse(&settings.theme));
            theme::use_system_colours(&cc.egui_ctx, settings.system_colors);
            let mut window = SettingsWindow::new(page);
            window.app_title_bar = app_title_bar;
            // Before the first frame, or a window opened in the background draws small.
            window.follow_text_scale(&cc.egui_ctx, theme::desktop_text_scale());
            Ok(Box::new(window))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("[vinowhisper-gui] {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
