use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, Region};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::channel::{self, Sender};
use smithay_client_toolkit::reexports::calloop::generic::Generic;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay_client_toolkit::reexports::calloop::{
    EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction,
};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_output, wl_seat::WlSeat, wl_shm, wl_surface,
};
use smithay_client_toolkit::reexports::client::{Connection, Dispatch, QueueHandle, delegate_noop};
use smithay_client_toolkit::reexports::protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_registry, registry_handlers};
use vino_ui::egui::Theme;

mod dictating;
mod settings_window;
mod surface;
mod wayland;

pub use settings_window::settings_command;
use settings_window::{open_settings_window, spawn_settings};
use surface::Overlay;

use crate::announce;
use crate::appearance;
use crate::captions::{Captions, Phase};
use crate::dictation::{Action, Dictation, Recent, Spacing};
use crate::dictator::Dictator;
use crate::idle::{self, IdleTimer};
use crate::install;
use crate::ipc::{self, Request};
use crate::media::Media;
use crate::paint::{self, Frame, Painter};
use crate::portal::Portal;
use crate::protocol::{Dictate, Event};
use crate::session::{self, Session};
use crate::settings::{Position, Server, Settings, Source, Speech};
use crate::shortcut::{self, Shortcut};
use crate::tray::{self, Tray};
use crate::updates;

const KILL_AFTER: Duration = Duration::from_secs(4);
const QUIT_AFTER: Duration = Duration::from_secs(5);

const TICK: Duration = Duration::from_secs(1);

const SWITCH_REFUSED: &str = "Finish dictating before changing speech settings";
const COPIED: &str = "Copied";
const COPY_REFUSED: &str = "Finish dictating before copying";
const NO_SETTINGS_WINDOW: &str =
    "Settings window not found. Run vinowhisper-setup --gui to install it.";
const BUSY: &str = "vinowhisper-tray is busy; try again";
const ANSWER_WITHIN: Duration = Duration::from_millis(1500);
const _: () = assert!(ANSWER_WITHIN.as_millis() < ipc::TIMEOUT.as_millis());
const NOTICE_FOR: Duration = Duration::from_secs(3);
// Each applied switch costs a model load, so wait out a burst of menu clicks.
const SPEECH_SETTLE: Duration = Duration::from_millis(1500);

#[derive(Debug)]
pub enum Command {
    Show,
    Hide,
    Toggle,
    Quit,
    Theme(Theme),
    HighContrast(bool),
    Reload(mpsc::Sender<ipc::Reply>),
    QueryShortcuts(mpsc::Sender<ipc::Reply>),
    SetSource(Source),
    SpeechApplied,
    CopyRecent(u64),
    ClearRecent,
    UpdateFound(String),
    OpenAbout,
    ConfigureShortcut,
    OpenSettings,
    OpenVocabulary,
    SetAutostart(bool),
    AutostartSet(Result<bool, String>),
    Shortcut(shortcut::State),
    DictateKey {
        down: bool,
    },
    Dictation {
        generation: u64,
        event: Dictate,
    },
    DictatorExited {
        generation: u64,
        message: String,
    },
    Typed(Result<(), String>),
    Copied(Result<(), String>),
    Caption {
        generation: u64,
        event: Event,
    },
    CaptionExited {
        generation: u64,
        success: bool,
        status: String,
        stderr: Vec<String>,
    },
}

pub struct Options {
    pub visible: bool,
    pub settings: bool,
    pub source: Option<Source>,
    pub caption: Option<PathBuf>,
}

pub struct App {
    registry: RegistryState,
    outputs: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pool: SlotPool,
    scaling: Option<(WpFractionalScaleManagerV1, WpViewporter)>,
    qh: QueueHandle<App>,
    overlay: Option<Overlay>,
    pill: Option<Overlay>,
    painter: Painter,

    captions: Captions,
    settings: Settings,
    speech: Speech,
    server: Server,
    speech_pending: u32,
    speech_debounce: u64,
    source_override: Option<Source>,
    visible: bool,
    session: Option<Session>,
    generation: u64,
    restart_pending: bool,
    quitting: bool,
    caption_program: Option<PathBuf>,
    caption_override: Option<PathBuf>,
    autostart: bool,

    handle: LoopHandle<'static, App>,
    ticking: bool,
    signal: LoopSignal,
    tx: Sender<Command>,
    tray: Option<tray::Handle>,
    tray_view: Option<tray::View>,
    shortcut: Shortcut,
    shortcut_state: shortcut::State,

    dictation: Dictation,
    recent: Recent,
    spacing: Spacing,
    dictator: Option<Dictator>,
    dictator_generation: u64,
    dictate_program: Option<PathBuf>,
    server_program: Option<PathBuf>,
    portal: Portal,
    media: Media,
    lingering: Option<u64>,
    idle: bool,
    idle_timer: Option<IdleTimer>,
    tray_passive: bool,
    update: Option<String>,
}

pub fn run(options: Options) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|err| {
        format!(
            "no Wayland session available ({err}). The overlay requires Wayland; use \
             vinowhisper-caption in a terminal instead."
        )
    })?;
    let (globals, queue) =
        registry_queue_init::<App>(&conn).map_err(|err| format!("Wayland registry: {err}"))?;
    let qh = queue.handle();
    let compositor =
        CompositorState::bind(&globals, &qh).map_err(|err| format!("wl_compositor: {err}"))?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| {
        "this compositor does not support wlr-layer-shell, which is required for the floating \
         overlay. Supported compositors include KDE Plasma, Sway, Hyprland, niri, and COSMIC \
         (GNOME does not support it). Use vinowhisper-caption in a terminal instead."
            .to_owned()
    })?;
    let shm = Shm::bind(&globals, &qh).map_err(|err| format!("wl_shm: {err}"))?;
    let scaling = match (
        globals.bind::<WpFractionalScaleManagerV1, _, _>(&qh, 1..=1, ()),
        globals.bind::<WpViewporter, _, _>(&qh, 1..=1, ()),
    ) {
        (Ok(manager), Ok(viewporter)) => Some((manager, viewporter)),
        _ => None,
    };
    let pool = SlotPool::new(1 << 20, &shm).map_err(|err| format!("shared memory: {err}"))?;

    let mut event_loop = EventLoop::<App>::try_new().map_err(|err| format!("event loop: {err}"))?;
    let handle = event_loop.handle();
    WaylandSource::new(conn.clone(), queue)
        .insert(handle.clone())
        .map_err(|err| format!("Wayland event source: {err}"))?;
    let (tx, commands) = channel::channel();
    handle
        .insert_source(commands, |event, _, app: &mut App| {
            if let channel::Event::Msg(command) = event {
                app.handle(command);
            }
        })
        .map_err(|err| format!("command channel: {err}"))?;

    let ipc = listen_for_requests(tx.clone())?;
    // Before the portal: it refuses a shortcut to an app with no desktop file.
    ensure_launcher();
    let settings = Settings::load();
    let shortcut = Shortcut::spawn(settings.shortcut.clone(), tx.clone());
    let portal = Portal::spawn(tx.clone(), settings.typing_idle_minutes);
    appearance::follow(tx.clone());
    let mut painter = Painter::new();
    painter.set_theme(appearance::before_the_portal_answers());
    let mut app = App {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        shm,
        pool,
        scaling,
        qh,
        overlay: None,
        pill: None,
        painter,
        captions: Captions::new(),
        ticking: false,
        settings,
        speech: Speech::load(),
        server: Server::load(),
        speech_pending: 0,
        speech_debounce: 0,
        source_override: options.source,
        visible: false,
        session: None,
        generation: 0,
        restart_pending: false,
        quitting: false,
        caption_program: session::find_caption(options.caption.as_deref()),
        dictate_program: session::find_sibling(session::DICTATE, options.caption.as_deref()),
        server_program: session::find_sibling(session::SERVER, options.caption.as_deref()),
        caption_override: options.caption,
        autostart: install::autostart_enabled(),
        handle,
        signal: event_loop.get_signal(),
        tx: tx.clone(),
        tray: None,
        tray_view: None,
        shortcut,
        shortcut_state: shortcut::State::Pending,
        dictation: Dictation::new(),
        recent: Recent::default(),
        spacing: Spacing::default(),
        dictator: None,
        dictator_generation: 0,
        portal,
        media: Media::new(),
        lingering: None,
        idle: false,
        idle_timer: None,
        tray_passive: false,
        update: None,
    };
    app.idle_timer = watch_idle(&app.handle);
    app.start_dictator();
    let view = app.view();
    app.tray = tray::spawn(Tray::new(tx, view.clone()));
    app.tray_view = Some(view);
    if options.visible {
        app.show();
    }
    if options.settings {
        app.open_settings(&[]);
    }
    app.track_idle();
    app.sync_tray();
    app.remind_of_updates();

    event_loop
        .run(None, &mut app, |_| {})
        .map_err(|err| format!("event loop: {err}"))?;

    if let Some(tray) = app.tray.take() {
        tray.shutdown().wait();
    }
    drop(ipc);
    Ok(())
}

fn listen_for_requests(tx: Sender<Command>) -> Result<Option<ipc::Listener>, String> {
    match ipc::listen(move |request| forward(&tx, request)) {
        Ok(listener) => Ok(Some(listener)),
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => Err(err.to_string()),
        Err(err) => {
            eprintln!(
                "[vinowhisper-tray] `vinowhisper-tray toggle` will not reach this instance: {err}"
            );
            Ok(None)
        }
    }
}

enum Route {
    Send(Vec<Command>),
    AwaitAnswer(fn(mpsc::Sender<ipc::Reply>) -> Command),
    AnswerNow,
    SummariesReady,
}

fn route(request: Request) -> Route {
    let key = |down| Command::DictateKey { down };
    match request {
        Request::Show => Route::Send(vec![Command::Show]),
        Request::Hide => Route::Send(vec![Command::Hide]),
        Request::Toggle => Route::Send(vec![Command::Toggle]),
        Request::Quit => Route::Send(vec![Command::Quit]),
        Request::Reload => Route::AwaitAnswer(Command::Reload),
        Request::Shortcuts => Route::AwaitAnswer(Command::QueryShortcuts),
        Request::ConfigureShortcut => Route::Send(vec![Command::ConfigureShortcut]),
        // (pinned by `tests::a_dictate_request_is_a_tap_of_the_key`)
        Request::Dictate => Route::Send(vec![key(true), key(false)]),
        Request::DictatePress => Route::Send(vec![key(true)]),
        Request::DictateRelease => Route::Send(vec![key(false)]),
        Request::Ping => Route::AnswerNow,
        Request::SummariesReady => Route::SummariesReady,
    }
}

fn forward(tx: &Sender<Command>, request: Request) -> ipc::Reply {
    match route(request) {
        Route::Send(commands) => {
            for command in commands {
                let _ = tx.send(command);
            }
        }
        Route::AwaitAnswer(command) => return await_answer(tx, command),
        Route::AnswerNow => {}
        Route::SummariesReady => crate::summaries::announce_ready(open_settings_window),
    }
    Ok(String::new())
}

fn await_answer(
    tx: &Sender<Command>,
    command: fn(mpsc::Sender<ipc::Reply>) -> Command,
) -> ipc::Reply {
    let (answer, reply) = mpsc::channel();
    let _ = tx.send(command(answer));
    reply
        .recv_timeout(ANSWER_WITHIN)
        .unwrap_or_else(|_| Err(BUSY.into()))
}

fn ensure_launcher() {
    match install::ensure_launcher() {
        Ok(Some(path)) => eprintln!(
            "[vinowhisper-tray] added a launcher at {} (the shortcut portal needs one)",
            path.display()
        ),
        Ok(None) => {}
        Err(err) => eprintln!("[vinowhisper-tray] no launcher, so no global shortcut: {err}"),
    }
}

impl App {
    fn handle(&mut self, command: Command) {
        match command {
            Command::Show => self.show(),
            Command::Hide => self.hide(),
            Command::Toggle if self.visible => self.hide(),
            Command::Toggle => self.show(),
            Command::Quit => self.quit(),
            Command::Theme(theme) => {
                self.painter.set_theme(theme);
                self.draw();
                self.draw_pill();
            }
            Command::HighContrast(high) => {
                self.painter.set_high_contrast(high);
                self.draw();
                self.draw_pill();
            }
            Command::Reload(answer) => {
                let _ = answer.send(self.reload());
            }
            Command::QueryShortcuts(answer) => {
                let _ = answer.send(Ok(shortcut::to_json(&self.shortcut_state)));
            }
            Command::SetSource(source) => self.set_source(source),
            Command::SpeechApplied => self.speech_applied(),
            Command::CopyRecent(id) => self.copy_recent(id),
            Command::ClearRecent => self.recent.clear(),
            Command::UpdateFound(tag) => self.update_found(tag),
            Command::OpenAbout => self.open_settings(&["--page".into(), "about".into()]),
            Command::ConfigureShortcut => self.shortcut.configure(),
            Command::OpenSettings => self.open_settings(&[]),
            Command::OpenVocabulary => self.open_settings(&["--page".into(), "dictation".into()]),
            Command::SetAutostart(enabled) => self.set_autostart(enabled),
            Command::AutostartSet(Ok(enabled)) => self.autostart = enabled,
            Command::AutostartSet(Err(err)) => {
                eprintln!("[vinowhisper-tray] could not change start at login: {err}");
                self.autostart = install::autostart_enabled();
            }
            Command::Shortcut(state) => self.shortcut_state = state,
            Command::DictateKey { down } => {
                let action = self.dictation.key(down, Instant::now());
                trace(format_args!(
                    "key {} -> {action:?}, now {:?}",
                    if down { "down" } else { "up" },
                    self.dictation.phase()
                ));
                self.dictate(action);
            }
            Command::Dictation { generation, event } => {
                if self.dictator_is(generation) {
                    self.on_dictate_event(event);
                }
            }
            Command::DictatorExited {
                generation,
                message,
            } => {
                if self.dictator_is(generation) {
                    self.dictator = None;
                    self.dictation.child_exited(message);
                    self.dictate(None);
                }
            }
            Command::Copied(result) => match result {
                Ok(()) => self.flash(COPIED),
                Err(why) => self.flash(&format!("Not copied: {why}")),
            },
            Command::Typed(result) => {
                self.spacing.pasted(result.is_ok(), Instant::now());
                self.dictation.pasted(result);
                self.dictate(None);
            }
            Command::Caption { generation, event } => {
                if self.is_current(generation) {
                    self.on_caption_event(event);
                }
            }
            Command::CaptionExited {
                generation,
                success,
                status,
                stderr,
            } => self.session_ended(generation, success, &status, &stderr),
        }
        self.track_idle();
        self.sync_tray();
    }

    fn on_dictate_event(&mut self, event: Dictate) {
        match &event {
            Dictate::Level { .. } => {}
            Dictate::Dictated { text } => trace(format_args!(
                "dictate says Dictated ({} chars)",
                text.chars().count()
            )),
            event => trace(format_args!("dictate says {event:?}")),
        }
        let action = self.dictation.event(event);
        if let Some(Action::Paste(text)) = &action {
            self.recent.push(text);
        }
        self.dictate(action);
    }

    fn on_caption_event(&mut self, event: Event) {
        let before = self.captions.frame();
        let was_stacked = self.captions.stacked();
        self.captions.apply(event);
        if self.captions.stacked() != was_stacked {
            self.place();
        }
        if self.captions.silent_long_enough_to_hide() {
            trace(format_args!("silent past hide_after_silence_s, hiding"));
            self.hide();
        } else if self.captions.frame() != before {
            self.draw();
        }
    }

    fn track_idle(&mut self) {
        if self.visible || self.dictation.pill().is_some() {
            if std::mem::take(&mut self.idle)
                && let Some(timer) = &self.idle_timer
            {
                let _ = timer.disarm();
            }
            self.tray_passive = false;
            return;
        }
        let minutes = self.settings.tray_idle_minutes;
        if self.idle || minutes == 0 {
            return;
        }
        self.idle = true;
        if let Some(timer) = &self.idle_timer
            && let Err(err) = timer.arm(Duration::from_secs(minutes.saturating_mul(60)))
        {
            eprintln!("[vinowhisper-tray] could not start the tray's idle timer: {err}");
        }
    }

    fn remind_of_updates(&mut self) {
        let timer = Timer::from_duration(updates::FIRST_LOOK);
        let started = self.handle.insert_source(timer, |_, _, app: &mut App| {
            if app.settings.update_reminders {
                let tx = app.tx.clone();
                std::thread::spawn(move || {
                    if let Some(tag) = updates::look() {
                        let _ = tx.send(Command::UpdateFound(tag));
                    }
                });
            }
            TimeoutAction::ToDuration(updates::LOOK_EVERY)
        });
        if let Err(err) = started {
            eprintln!("[vinowhisper-tray] no update reminders: {err}");
        }
    }

    // Installing restarts the server and this tray, so it waits for an hourly look that finds
    // nothing being captioned or dictated.
    fn update_found(&mut self, tag: String) {
        if !self.settings.update_reminders {
            return;
        }
        self.update = Some(tag.clone());
        let command = self.settings.auto_update.then(updates::unasked).flatten();
        let in_use = self.visible || self.session.is_some() || self.dictation.is_busy();
        if command.is_some() && in_use {
            return;
        }
        std::thread::spawn(move || match command {
            Some(command) if updates::first_try(&tag) => updates::install(&command, &tag),
            _ => updates::notify(&tag),
        });
    }

    fn show(&mut self) {
        if self.quitting {
            return;
        }
        self.visible = true;
        if self.overlay.is_none() {
            self.create_overlay();
        }
        self.start_session();
        self.place_pill();
    }

    fn hide(&mut self) {
        self.visible = false;
        self.overlay = None;
        self.stop_session();
        self.place_pill();
    }

    fn quit(&mut self) {
        self.quitting = true;
        self.visible = false;
        self.overlay = None;
        self.pill = None;
        self.dictator = None;
        self.media.finish();
        if self.session.is_none() {
            self.signal.stop();
            return;
        }
        self.stop_session();
        let _ = self
            .handle
            .insert_source(Timer::from_duration(QUIT_AFTER), |_, _, app| {
                app.signal.stop();
                TimeoutAction::Drop
            });
    }

    fn source(&self) -> Source {
        self.source_override.unwrap_or(self.settings.source)
    }

    fn set_source(&mut self, source: Source) {
        let changed = source != self.source();
        self.source_override = None;
        if self.settings.source != source {
            self.settings.source = source;
            self.settings.save();
        }
        if changed {
            self.restart_session();
        }
    }

    fn reload(&mut self) -> ipc::Reply {
        let was = self.source();
        let old = std::mem::replace(&mut self.settings, Settings::load());
        let changes = self.settings.changes_from(&old);
        if changes.source {
            // The file's new source beats a one-run --source flag.
            self.source_override = None;
        }
        if self.source() != was {
            self.restart_session();
        }
        if changes.placement {
            self.place();
        }
        self.captions
            .set_hide_after(self.settings.hide_after_silence_s);
        self.portal
            .set_idle_minutes(self.settings.typing_idle_minutes);
        if changes.tray_idle && std::mem::take(&mut self.idle) {
            // Disarmed here, armed again with the new time at the end of handle().
            if let Some(timer) = &self.idle_timer {
                let _ = timer.disarm();
            }
        }
        if changes.shortcut {
            eprintln!(
                "[vinowhisper-tray] the shortcut in gui.json changed; an existing binding is \
                 changed from vinowhisper-gui (Shortcuts), not here"
            );
        }
        // Undo a refused switch in the file the settings window reads.
        if !self.try_set_server(Server::load()) {
            self.server.save();
            return Err(SWITCH_REFUSED.into());
        }
        if !self.try_set_speech(Speech::load()) {
            self.speech.save();
            return Err(SWITCH_REFUSED.into());
        }
        Ok(String::new())
    }

    // The server reads its device from server.json when it starts.
    fn try_set_server(&mut self, server: Server) -> bool {
        if server == self.server {
            return true;
        }
        if self.dictation.is_busy() {
            self.refuse_speech_switch();
            return false;
        }
        self.server = server;
        self.restart_server();
        true
    }

    fn try_set_speech(&mut self, speech: Speech) -> bool {
        let speech = speech.normalised();
        if speech == self.speech {
            return true;
        }
        if self.dictation.is_busy() {
            self.refuse_speech_switch();
            return false;
        }
        self.speech = speech;
        speech.save();
        self.restart_server();
        true
    }

    fn restart_server(&mut self) {
        // Captions stop first so nothing is mid-request when the server goes away.
        self.stop_session();
        self.speech_debounce += 1;
        let ticket = self.speech_debounce;
        let _ = self.handle.insert_source(
            Timer::from_duration(SPEECH_SETTLE),
            move |_, _, app: &mut App| {
                if app.speech_debounce == ticket && !app.quitting {
                    app.apply_speech();
                }
                TimeoutAction::Drop
            },
        );
    }

    fn open_settings(&mut self, args: &[String]) {
        if spawn_settings(args).is_err() {
            self.flash(NO_SETTINGS_WINDOW);
        }
    }

    fn apply_speech(&mut self) {
        self.speech_pending += 1;
        let tx = self.tx.clone();
        let server = self.server_program.clone();
        std::thread::spawn(move || {
            session::stop_server(server.as_deref());
            let _ = tx.send(Command::SpeechApplied);
        });
    }

    // A restart drops the request in flight and the audio recorded so far, so say no.
    fn refuse_speech_switch(&mut self) {
        eprintln!("[vinowhisper-tray] speech setting not changed: {SWITCH_REFUSED}");
        self.flash(SWITCH_REFUSED);
        self.resend_tray_view();
    }

    fn resend_tray_view(&mut self) {
        self.tray_view = None;
        self.sync_tray();
    }

    fn flash(&mut self, message: &str) {
        let id = self.dictation.notice(message);
        self.show_pill();
        let _ = self.handle.insert_source(
            Timer::from_duration(NOTICE_FOR),
            move |_, _, app: &mut App| {
                app.dictation.clear_notice(id);
                // Not draw_pill: with no dictation left, the pill has to go, not be redrawn.
                app.show_pill();
                TimeoutAction::Drop
            },
        );
    }

    fn copy_recent(&mut self, id: u64) {
        if self.dictation.is_busy() {
            self.flash(COPY_REFUSED);
            return;
        }
        let Some(text) = self.recent.get(id) else {
            return;
        };
        if !self.portal.copy(text.to_owned()) {
            self.flash("Not copied: desktop portal connection closed");
        }
    }

    fn speech_applied(&mut self) {
        self.speech_pending = self.speech_pending.saturating_sub(1);
        // Only the last of several quick switches restarts, or an earlier stop could hit the new server.
        if self.speech_pending == 0 && self.visible && !self.quitting {
            self.start_session();
        }
    }

    fn is_current(&self, generation: u64) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.generation == generation)
    }

    fn start_session(&mut self) {
        match &self.session {
            Some(session) if session.stopping() => {
                self.restart_pending = true;
                return;
            }
            Some(_) => return,
            None => {}
        }
        self.generation += 1;
        self.captions.reset();
        self.captions
            .set_hide_after(self.settings.hide_after_silence_s);
        match &self.caption_program {
            None => self.captions.fail(session::not_found_message()),
            Some(program) => {
                match Session::start(
                    program,
                    self.source(),
                    self.settings.save_transcripts,
                    self.settings.echo_cancel,
                    self.generation,
                    self.tx.clone(),
                ) {
                    Ok(session) => self.session = Some(session),
                    Err(err) => self
                        .captions
                        .fail(format!("Could not start {}: {err}", program.display())),
                }
            }
        }
        self.draw();
        self.start_ticking();
    }

    fn start_ticking(&mut self) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        let _ = self
            .handle
            .insert_source(Timer::from_duration(TICK), |_, _, app: &mut App| {
                if app.overlay.is_some() && *app.captions.phase() == Phase::Starting {
                    app.draw();
                    TimeoutAction::ToDuration(TICK)
                } else {
                    app.ticking = false;
                    TimeoutAction::Drop
                }
            });
    }

    fn stop_session(&mut self) {
        self.restart_pending = false;
        let Some(session) = &mut self.session else {
            return;
        };
        if session.stopping() {
            return;
        }
        session.interrupt();
        let generation = session.generation;
        let _ = self
            .handle
            .insert_source(Timer::from_duration(KILL_AFTER), move |_, _, app| {
                if let Some(session) = &app.session
                    && session.generation == generation
                {
                    eprintln!("[vinowhisper-tray] vinowhisper-caption ignored SIGINT; killing it");
                    session.kill();
                }
                TimeoutAction::Drop
            });
    }

    fn restart_session(&mut self) {
        if self.session.is_some() {
            self.stop_session();
            self.restart_pending = self.visible;
        } else if self.visible {
            self.start_session();
        }
    }

    fn session_ended(&mut self, generation: u64, success: bool, status: &str, stderr: &[String]) {
        if !self.is_current(generation) {
            return;
        }
        let asked_to_stop = self
            .session
            .take()
            .is_some_and(|session| session.stopping());
        if !asked_to_stop && !success && !matches!(self.captions.phase(), Phase::Failed(_)) {
            let why = stderr
                .last()
                .cloned()
                .unwrap_or_else(|| format!("vinowhisper-caption exited ({status})"));
            self.captions.fail(why);
        } else {
            self.captions.ended();
        }
        if self.quitting {
            self.signal.stop();
            return;
        }
        if std::mem::take(&mut self.restart_pending) && self.visible {
            self.start_session();
        }
        self.draw();
    }

    fn view(&self) -> tray::View {
        tray::View {
            visible: self.visible,
            source: self.source(),
            status: tray::caption_status(
                self.visible,
                self.captions.phase(),
                self.captions.device(),
                self.captions.degraded(),
            ),
            dictation: self.dictation.status(),
            passive: self.tray_passive,
            shortcut: self.shortcut_state.clone(),
            autostart: self.autostart,
            recent: self.recent.clone(),
            update: self
                .update
                .clone()
                .filter(|_| self.settings.update_reminders),
        }
    }

    fn set_autostart(&mut self, enabled: bool) {
        if crate::settings::sandbox::flatpak_id().is_some() {
            // The portal may ask the user first; the overlay keeps drawing meanwhile.
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let set = install::set_autostart(enabled, None)
                    .map(|()| enabled)
                    .map_err(|err| err.to_string());
                let _ = tx.send(Command::AutostartSet(set));
            });
            return;
        }
        match install::set_autostart(enabled, self.caption_override.as_deref()) {
            Ok(()) => self.autostart = enabled,
            Err(err) => eprintln!("[vinowhisper-tray] could not change start at login: {err}"),
        }
    }

    fn sync_tray(&mut self) {
        let view = self.view();
        if self.tray_view.as_ref() == Some(&view) {
            return;
        }
        if let Some(tray) = &self.tray {
            tray::show(tray, view.clone());
        }
        self.tray_view = Some(view);
    }
}

fn watch_idle(handle: &LoopHandle<'static, App>) -> Option<IdleTimer> {
    let timer = IdleTimer::new().and_then(|timer| Ok((timer.watcher()?, timer)));
    let (watcher, timer) = match timer {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("[vinowhisper-tray] no idle timer, the tray icon stays in view: {err}");
            return None;
        }
    };
    let source = Generic::new(watcher, Interest::READ, Mode::Level);
    handle
        .insert_source(source, |_, fd, app: &mut App| {
            if idle::fired(&**fd) && app.idle {
                app.tray_passive = true;
                app.sync_tray();
            }
            Ok(PostAction::Continue)
        })
        .map_err(|err| eprintln!("[vinowhisper-tray] no idle timer: {err}"))
        .ok()?;
    Some(timer)
}

pub fn trace(message: std::fmt::Arguments) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("VINOWHISPER_TRAY_TRACE").is_some_and(|v| v == "1")) {
        eprintln!("[vinowhisper-tray] {message}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dictate_request_is_a_tap_of_the_key() {
        let Route::Send(commands) = route(Request::Dictate) else {
            panic!("dictate is sent, not answered");
        };
        assert!(matches!(
            commands.as_slice(),
            [
                Command::DictateKey { down: true },
                Command::DictateKey { down: false }
            ]
        ));
    }

    #[test]
    fn press_and_release_requests_are_one_key_edge_each() {
        for (request, down) in [
            (Request::DictatePress, true),
            (Request::DictateRelease, false),
        ] {
            let Route::Send(commands) = route(request) else {
                panic!("{request:?} is sent, not answered");
            };
            assert!(
                matches!(commands.as_slice(), [Command::DictateKey { down: d }] if *d == down),
                "{request:?}"
            );
        }
    }

    #[test]
    fn reload_and_shortcuts_wait_for_the_event_loops_answer() {
        for request in [Request::Reload, Request::Shortcuts] {
            assert!(
                matches!(route(request), Route::AwaitAnswer(_)),
                "{request:?}"
            );
        }
        assert!(matches!(route(Request::Ping), Route::AnswerNow));
    }

    #[test]
    fn an_event_loop_that_never_answers_is_reported_busy() {
        let (tx, _commands) = channel::channel();
        assert_eq!(await_answer(&tx, Command::Reload), Err(BUSY.into()));
    }
}
