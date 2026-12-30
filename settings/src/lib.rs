use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub mod sandbox;
pub mod upgrade;
pub mod version;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Output,
    Mic,
    Both,
}

impl Source {
    pub const ALL: [Source; 3] = [Source::Output, Source::Mic, Source::Both];

    pub fn as_arg(self) -> &'static str {
        match self {
            Source::Output => "output",
            Source::Mic => "mic",
            Source::Both => "both",
        }
    }

    pub fn parse(value: &str) -> Option<Source> {
        Source::ALL
            .into_iter()
            .find(|source| source.as_arg() == value)
    }
}

/// Whether the mic lane of a two-lane session has their voice taken out of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EchoCancel {
    /// On for speakers, off for Bluetooth, USB and headphone outputs.
    #[default]
    Auto,
    On,
    Off,
}

impl EchoCancel {
    pub const ALL: [EchoCancel; 3] = [EchoCancel::Auto, EchoCancel::On, EchoCancel::Off];

    pub fn as_arg(self) -> &'static str {
        match self {
            EchoCancel::Auto => "auto",
            EchoCancel::On => "on",
            EchoCancel::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Position {
    #[default]
    Bottom,
    Top,
}

impl Position {
    pub const ALL: [Position; 2] = [Position::Bottom, Position::Top];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl TextSize {
    pub const ALL: [TextSize; 3] = [TextSize::Small, TextSize::Medium, TextSize::Large];

    pub fn caption_px(self) -> f32 {
        match self {
            TextSize::Small => 20.0,
            TextSize::Medium => 26.0,
            TextSize::Large => 34.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    En,
    Fr,
    De,
    Es,
    Auto,
    Bg,
    Hr,
    Cs,
    Da,
    Nl,
    Et,
    Fi,
    El,
    Hu,
    It,
    Lv,
    Lt,
    Mt,
    Pl,
    Pt,
    Ro,
    Sk,
    Sl,
    Sv,
    Ru,
    Uk,
    Ko,
    Vi,
}

impl Language {
    pub const WHISPER: [Language; 5] = [
        Language::En,
        Language::Fr,
        Language::De,
        Language::Es,
        Language::Auto,
    ];

    // config.languages("canary-1b-v2") (pinned by
    // `tests::every_whisper_language_is_offered_by_every_model`)
    pub const CANARY: [Language; 26] = [
        Language::En,
        Language::Bg,
        Language::Hr,
        Language::Cs,
        Language::Da,
        Language::Nl,
        Language::Et,
        Language::Fi,
        Language::Fr,
        Language::De,
        Language::El,
        Language::Hu,
        Language::It,
        Language::Lv,
        Language::Lt,
        Language::Mt,
        Language::Pl,
        Language::Pt,
        Language::Ro,
        Language::Sk,
        Language::Sl,
        Language::Es,
        Language::Sv,
        Language::Ru,
        Language::Uk,
        Language::Auto,
    ];

    // config.languages("cohere-transcribe-2.0-nano") (pinned by
    // `tests::every_whisper_language_is_offered_by_every_model`)
    pub const COHERE: [Language; 12] = [
        Language::En,
        Language::Nl,
        Language::Fr,
        Language::De,
        Language::El,
        Language::It,
        Language::Ko,
        Language::Pl,
        Language::Pt,
        Language::Es,
        Language::Vi,
        Language::Auto,
    ];
}

/// The speech model the server loads (config.MODELS), picked in the settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpeechModel {
    #[serde(rename = "whisper-small")]
    Whisper,
    #[serde(rename = "canary-1b-v2")]
    Canary,
    #[default]
    #[serde(rename = "cohere-transcribe-2.0-nano")]
    Cohere,
}

impl SpeechModel {
    pub const ALL: [SpeechModel; 3] = [
        SpeechModel::Whisper,
        SpeechModel::Canary,
        SpeechModel::Cohere,
    ];

    /// Downloaded ready to run; vinowhisper-setup exports Whisper instead.
    pub const PREBUILT: [SpeechModel; 2] = [SpeechModel::Canary, SpeechModel::Cohere];

    pub fn translates(self) -> bool {
        self != SpeechModel::Cohere
    }

    /// Leaves fillers out as it decodes, without the cleanup model.
    pub fn cleans(self) -> bool {
        self == SpeechModel::Cohere
    }

    pub fn detects_language(self) -> bool {
        self != SpeechModel::Canary
    }

    /// The command that takes `model status|fetch|delete`.
    pub fn program(self) -> &'static str {
        match self {
            SpeechModel::Whisper => "vinowhisper-whisper",
            SpeechModel::Canary => "vinowhisper-canary",
            SpeechModel::Cohere => "vinowhisper-cohere",
        }
    }

    pub fn languages(self) -> &'static [Language] {
        match self {
            SpeechModel::Whisper => &Language::WHISPER,
            SpeechModel::Canary => &Language::CANARY,
            SpeechModel::Cohere => &Language::COHERE,
        }
    }

    // config.model_dir's names, either variant.
    fn export_dirs(self) -> &'static [&'static str] {
        match self {
            SpeechModel::Whisper => &["whisper-small.en-ov", "whisper-small.en-ov-stateful"],
            SpeechModel::Canary => &["canary-1b-v2-ov", "canary-1b-v2-ov-fp16"],
            SpeechModel::Cohere => &["cohere-transcribe-2.0-nano-ov"],
        }
    }

    pub fn installed(self) -> bool {
        self.export_dirs()
            .iter()
            .any(|name| has_xml(&models_dir().join(name)))
    }

    /// What runs when no model is saved, like config.default_model
    /// (pinned by `tests::an_exported_whisper_outranks_the_default`).
    fn unsaved(models: &Path) -> SpeechModel {
        let whisper = SpeechModel::Whisper.export_dirs().iter();
        if whisper
            .chain(&MULTILINGUAL_DIRS)
            .any(|name| has_xml(&models.join(name)))
        {
            SpeechModel::Whisper
        } else {
            SpeechModel::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Task {
    #[default]
    Transcribe,
    Translate,
}

/// language.json, which the server and `vinowhisper-setup` also read and write (config.LANGUAGE_FILE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Speech {
    pub language: Language,
    pub task: Task,
    pub model: SpeechModel,
}

impl Speech {
    pub fn path() -> PathBuf {
        config_home().join("vinowhisper/language.json")
    }

    pub fn load() -> Speech {
        Self::load_from(&Self::path(), SpeechModel::unsaved(&models_dir()))
    }

    pub fn load_from(path: &Path, unsaved: SpeechModel) -> Speech {
        let fallback = Speech {
            model: unsaved,
            ..Speech::default()
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return fallback;
        };
        // Field by field like config.load_language (pinned by
        // `tests::an_unknown_model_is_the_unsaved_one_and_keeps_the_language`,
        // `tests::a_language_the_model_lacks_is_english_like_the_server`).
        let Ok(serde_json::Value::Object(raw)) = serde_json::from_str(&text) else {
            return fallback;
        };
        let model: SpeechModel = raw
            .get("model")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or(unsaved);
        let language: Option<Language> = match raw.get("language") {
            None => Some(Language::En),
            Some(v) => serde_json::from_value(v.clone()).ok(),
        };
        let task: Option<Task> = match raw.get("task") {
            None => Some(Task::Transcribe),
            Some(v) => serde_json::from_value(v.clone()).ok(),
        };
        match language.zip(task) {
            Some((language, task))
                if Speech::is_normal(Speech {
                    language,
                    task,
                    model,
                }) =>
            {
                Speech {
                    language,
                    task,
                    model,
                }
            }
            _ => Speech {
                model,
                ..Speech::default()
            },
        }
    }

    fn is_normal(self) -> bool {
        self.normalised() == self
    }

    /// The pair the server would accept: English never translates, nor does a model
    /// that cannot, and an unknown language is English.
    pub fn normalised(mut self) -> Speech {
        if !self.model.languages().contains(&self.language) || self.auto_cannot_transcribe() {
            self.language = Language::En;
        }
        if self.language == Language::En || !self.model.translates() {
            self.task = Task::Transcribe;
        }
        self
    }

    // (pinned by `tests::canary_keeps_auto_only_to_translate`)
    fn auto_cannot_transcribe(self) -> bool {
        !self.model.detects_language()
            && self.language == Language::Auto
            && self.task == Task::Transcribe
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Err(err) = self.save_to(&path) {
            eprintln!("[vinowhisper] could not save {}: {err}", path.display());
        }
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        write_json(path, self)
    }
}

/// Hardware device the server compiles models for (`server.json`, config.SERVER_FILE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Device {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "NPU")]
    Npu,
    #[serde(rename = "GPU")]
    Gpu,
    #[serde(rename = "CPU")]
    Cpu,
}

impl Device {
    pub const ALL: [Device; 4] = [Device::Auto, Device::Npu, Device::Gpu, Device::Cpu];

    pub fn as_str(self) -> &'static str {
        match self {
            Device::Auto => "auto",
            Device::Npu => "NPU",
            Device::Gpu => "GPU",
            Device::Cpu => "CPU",
        }
    }

    pub fn parse(raw: &str) -> Option<Device> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "AUTO" => Some(Device::Auto),
            "NPU" => Some(Device::Npu),
            "GPU" => Some(Device::Gpu),
            "CPU" => Some(Device::Cpu),
            _ => None,
        }
    }
}

/// server.json, which the server and `vinowhisper-setup` also read and write (config.SERVER_FILE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub device: Device,
}

impl Server {
    pub fn path() -> PathBuf {
        config_home().join("vinowhisper/server.json")
    }

    pub fn load() -> Server {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &Path) -> Server {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Server::default();
        };
        let Ok(serde_json::Value::Object(raw)) = serde_json::from_str(&text) else {
            return Server::default();
        };
        let device = raw
            .get("device")
            .and_then(serde_json::Value::as_str)
            .and_then(Device::parse)
            .unwrap_or_default();
        Server { device }
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Err(err) = self.save_to(&path) {
            eprintln!("[vinowhisper] could not save {}: {err}", path.display());
        }
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        write_json(path, self)
    }
}

pub const DEFAULT_CLEANUP_BUDGET_S: f64 = 4.0;

/// When a dictation is sent for cleanup; Smart skips transcripts with nothing to fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CleanupMode {
    #[default]
    Smart,
    Always,
}

impl CleanupMode {
    pub const ALL: [CleanupMode; 2] = [CleanupMode::Smart, CleanupMode::Always];
}

/// cleanup.json, which the Python side reads at each key press (config.CLEANUP_FILE).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cleanup {
    pub enabled: bool,
    pub budget_s: f64,
    pub mode: CleanupMode,
}

impl Default for Cleanup {
    fn default() -> Self {
        Cleanup {
            enabled: false,
            budget_s: DEFAULT_CLEANUP_BUDGET_S,
            mode: CleanupMode::default(),
        }
    }
}

impl Cleanup {
    pub fn path() -> PathBuf {
        config_home().join("vinowhisper/cleanup.json")
    }

    pub fn load() -> Cleanup {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &Path) -> Cleanup {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Cleanup::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|err| {
            eprintln!("[vinowhisper] ignoring {}: {err}", path.display());
            Cleanup::default()
        })
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Err(err) = self.save_to(&path) {
            eprintln!("[vinowhisper] could not save {}: {err}", path.display());
        }
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        write_json(path, self)
    }
}

/// summaries.json, which the server and `vinowhisper-caption` read (config.SUMMARIES_FILE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Summaries {
    pub auto: bool,
}

impl Default for Summaries {
    fn default() -> Self {
        Summaries { auto: true }
    }
}

impl Summaries {
    pub fn path() -> PathBuf {
        config_home().join("vinowhisper/summaries.json")
    }

    pub fn load() -> Summaries {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &Path) -> Summaries {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Err(err) = write_json(&path, self) {
            eprintln!("[vinowhisper] could not save {}: {err}", path.display());
        }
    }
}

/// vocabulary.txt, one term per line, under the same line rules as vocabulary.py.
pub mod vocabulary {
    use std::io;
    use std::path::{Path, PathBuf};

    pub const MAX_TERMS: usize = 100;
    pub const MAX_TERM_CHARS: usize = 64;

    pub fn path() -> PathBuf {
        super::config_home().join("vinowhisper/vocabulary.txt")
    }

    fn term(line: &str) -> Option<String> {
        let term = line.split_whitespace().collect::<Vec<_>>().join(" ");
        let usable = !term.is_empty()
            && !term.starts_with('#')
            && !term.contains("<|")
            && term.chars().count() <= MAX_TERM_CHARS;
        usable.then_some(term)
    }

    fn same(a: &str, b: &str) -> bool {
        a.to_lowercase() == b.to_lowercase()
    }

    pub fn load_from(path: &Path) -> Vec<String> {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let mut terms: Vec<String> = Vec::new();
        for found in text.lines().filter_map(term) {
            if !terms.iter().any(|held| same(held, &found)) {
                terms.push(found);
            }
        }
        terms.truncate(MAX_TERMS);
        terms
    }

    /// `Ok(false)` when the term is unusable, already listed, or the list is full.
    pub fn add_to(path: &Path, new: &str) -> io::Result<bool> {
        let Some(new) = term(new) else {
            return Ok(false);
        };
        let held = load_from(path);
        if held.len() >= MAX_TERMS || held.iter().any(|term| same(term, &new)) {
            return Ok(false);
        }
        let mut text = std::fs::read_to_string(path).unwrap_or_default();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&new);
        text.push('\n');
        super::write_text(path, &text)?;
        Ok(true)
    }

    pub fn remove_from(path: &Path, old: &str) -> io::Result<()> {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let kept: String = text
            .lines()
            .filter(|line| term(line).is_none_or(|held| !same(&held, old)))
            .map(|line| format!("{line}\n"))
            .collect();
        super::write_text(path, &kept)
    }
}

pub fn transcripts_dir() -> PathBuf {
    data_home().join("vinowhisper/transcripts")
}

fn models_dir() -> PathBuf {
    data_home().join("vinowhisper/models")
}

const MULTILINGUAL_DIRS: [&str; 2] = ["whisper-small-ov", "whisper-small-ov-stateful"];

/// Whether the multilingual export exists, in either variant.
pub fn multilingual_installed() -> bool {
    MULTILINGUAL_DIRS
        .iter()
        .any(|name| has_xml(&models_dir().join(name)))
}

fn has_xml(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut entries| {
        entries.any(|entry| {
            entry.is_ok_and(|entry| entry.path().extension().is_some_and(|e| e == "xml"))
        })
    })
}

/// Where the sessions window's "Open in…" sends a session: the last one picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenIn {
    #[default]
    WordProcessor,
    TextEditor,
}

// The tray installs a desktop entry under it for the window's icon.
pub const SETTINGS_APP_ID: &str = "io.github.karanshukla.vinowhisper.settings";

// The tray's APP_ID.
pub const APP_ICON: &str = "io.github.karanshukla.vinowhisper";

// The entry's file being there is the setting, as for vinoSearch's search window. No
// StartupWMClass: the sessions window's app id is the settings window's.
pub const SESSIONS_ENTRY_ID: &str = "io.github.karanshukla.vinowhisper.sessions";

pub fn sessions_entry_in(data: &Path) -> PathBuf {
    data.join(format!("applications/{SESSIONS_ENTRY_ID}.desktop"))
}

pub fn sessions_entry_shown_in(data: &Path) -> bool {
    sessions_entry_in(data).is_file()
}

/// The real home's data directory: the host's menu does not read the Flatpak's own.
pub fn apps_data_home() -> PathBuf {
    match sandbox::flatpak_id() {
        Some(_) => sandbox::host_data_home(),
        None => data_home(),
    }
}

/// Write or remove the entry; `gui` is the vinowhisper-gui it runs with `--sessions`.
pub fn show_sessions_entry_in(data: &Path, show: bool, gui: &Path) -> io::Result<()> {
    let path = sessions_entry_in(data);
    if !show {
        return match std::fs::remove_file(&path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, sessions_desktop_entry(gui))
}

pub fn sessions_desktop_entry(gui: &Path) -> String {
    let exec = match sandbox::flatpak_id() {
        // Written on the host, where the path inside the sandbox means nothing.
        Some(app) => sandbox::host_exec("vinowhisper-gui", app),
        None => exec_arg(&gui.to_string_lossy()),
    };
    sessions_entry_running(&exec)
}

fn sessions_entry_running(exec: &str) -> String {
    format!(
        "[Desktop Entry]
Type=Application
Name=vinoWhisper Sessions
GenericName=Saved Caption Sessions
Comment=Transcripts and summaries of saved caption sessions
Exec={exec} --sessions
Icon={APP_ICON}
Terminal=false
Categories=Utility;Accessibility;
Keywords=transcript;summary;sessions;captions;subtitles;whisper;
StartupNotify=false
"
    )
}

/// One argument of a desktop entry's Exec key, quoted per the Desktop Entry spec.
pub fn exec_arg(arg: &str) -> String {
    const RESERVED: &[char] = &[
        ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(',
        ')', '`',
    ];
    if !arg.contains(RESERVED) {
        return arg.replace('%', "%%");
    }
    let mut quoted = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(c);
            }
            // Escaped once for the quoting and again for the key file.
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

pub const DEFAULT_SHORTCUT: &str = "LOGO+ALT+C";

pub const DEFAULT_TRAY_IDLE_MINUTES: u64 = 30;

pub const DEFAULT_HIDE_AFTER_SILENCE_S: u64 = 15;

pub const DEFAULT_TYPING_IDLE_MINUTES: u64 = 5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub source: Source,
    pub position: Position,
    pub size: TextSize,
    pub shortcut: String,
    pub tray_idle_minutes: u64,
    /// Seconds of silence before the captions hide themselves; 0 keeps them up.
    pub hide_after_silence_s: u64,
    pub save_transcripts: bool,
    /// Applies from the next session: the tray passes it as `--echo-cancel`.
    pub echo_cancel: EchoCancel,
    pub open_in: OpenIn,
    /// Import files with `--speakers`, which labels each voice in the transcript.
    pub label_speakers: bool,
    /// Pause MPRIS players that are playing while dictating, and resume them after.
    pub pause_media: bool,
    /// A space before a dictation typed straight after another one.
    pub smart_spacing: bool,
    /// Minutes the remote-desktop session stays open after a dictation; 0 keeps it open.
    pub typing_idle_minutes: u64,
    /// The windows use the desktop's title bar instead of drawing their own.
    pub system_title_bar: bool,
    /// The windows use the desktop's colours instead of vinoWhisper's.
    pub system_colors: bool,
    /// Light, dark, or follow the desktop (`"system"`, `"light"`, `"dark"`).
    pub theme: String,
    /// Ask GitHub once a day whether a newer release is out.
    pub update_reminders: bool,
    /// Install it too, when nothing is being captioned or dictated.
    pub auto_update: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            source: Source::default(),
            position: Position::default(),
            size: TextSize::default(),
            shortcut: DEFAULT_SHORTCUT.to_owned(),
            tray_idle_minutes: DEFAULT_TRAY_IDLE_MINUTES,
            hide_after_silence_s: DEFAULT_HIDE_AFTER_SILENCE_S,
            save_transcripts: false,
            echo_cancel: EchoCancel::default(),
            open_in: OpenIn::default(),
            label_speakers: false,
            pause_media: false,
            smart_spacing: false,
            typing_idle_minutes: DEFAULT_TYPING_IDLE_MINUTES,
            system_title_bar: false,
            system_colors: false,
            theme: "system".to_owned(),
            update_reminders: false,
            auto_update: false,
        }
    }
}

/// What a reload has to do, given the file as it was and as it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Changes {
    pub source: bool,
    /// Position or size: the overlay has to be placed again.
    pub placement: bool,
    pub tray_idle: bool,
    /// Only a hint to the portal on the first bind; see `Settings::shortcut`.
    pub shortcut: bool,
}

impl Settings {
    pub fn changes_from(&self, old: &Settings) -> Changes {
        Changes {
            source: self.source != old.source,
            placement: self.position != old.position || self.size != old.size,
            tray_idle: self.tray_idle_minutes != old.tray_idle_minutes,
            shortcut: self.shortcut != old.shortcut,
        }
    }

    pub fn path() -> PathBuf {
        config_home().join("vinowhisper/gui.json")
    }

    pub fn load() -> Settings {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &Path) -> Settings {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Settings::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|err| {
            eprintln!("[vinowhisper] ignoring {}: {err}", path.display());
            Settings::default()
        })
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Err(err) = self.save_to(&path) {
            eprintln!("[vinowhisper] could not save {}: {err}", path.display());
        }
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        write_json(path, self)
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

// Every loader reads a broken file as defaults, silently, so a save renames a whole file
// over it (pinned by `tests::a_save_replaces_the_file_rather_than_rewriting_it`,
// `tests::a_failed_save_leaves_the_old_file_and_no_partial`).
fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let text = serde_json::to_string_pretty(value).map_err(io::Error::other)? + "\n";
    write_text(path, &text)
}

fn write_text(path: &Path, text: &str) -> io::Result<()> {
    // (pinned by `tests::a_save_through_a_symlink_keeps_the_link`)
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let partial = dir.join(format!(".{name}.{}.partial", std::process::id()));
    let written = std::fs::File::create(&partial).and_then(|mut file| {
        io::Write::write_all(&mut file, text.as_bytes())?;
        file.sync_all()
    });
    match written.and_then(|()| std::fs::rename(&partial, &path)) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = std::fs::remove_file(&partial);
            Err(err)
        }
    }
}

fn xdg_dir(variable: &str, fallback: &str) -> PathBuf {
    xdg_dir_from(std::env::var_os(variable), &home(), fallback)
}

// Taken as given, relative or not, as config.py does: both sides must name the same files.
fn xdg_dir_from(value: Option<std::ffi::OsString>, home: &Path, fallback: &str) -> PathBuf {
    match value {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => home.join(fallback),
    }
}

pub fn config_home() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config")
}

pub fn data_home() -> PathBuf {
    xdg_dir("XDG_DATA_HOME", ".local/share")
}

pub fn state_home() -> PathBuf {
    xdg_dir("XDG_STATE_HOME", ".local/state")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn scratch(name: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vinowhisper-settings-test-{}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("gui.json")
    }

    #[test]
    fn two_scratch_dirs_with_one_name_do_not_share_a_path() {
        assert_ne!(scratch("same"), scratch("same"));
    }

    #[test]
    fn settings_survive_a_round_trip() {
        let path = scratch("round-trip");
        let settings = Settings {
            source: Source::Mic,
            position: Position::Top,
            size: TextSize::Large,
            shortcut: "CTRL+ALT+K".into(),
            tray_idle_minutes: 5,
            hide_after_silence_s: 40,
            save_transcripts: true,
            echo_cancel: EchoCancel::Off,
            open_in: OpenIn::TextEditor,
            label_speakers: true,
            pause_media: true,
            smart_spacing: true,
            typing_idle_minutes: 0,
            system_title_bar: true,
            system_colors: true,
            theme: "dark".into(),
            update_reminders: true,
            auto_update: true,
        };
        settings.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path), settings);
    }

    #[test]
    fn a_reload_names_only_what_changed() {
        let old = Settings::default();
        assert_eq!(old.changes_from(&old), Changes::default());

        let new = Settings {
            size: TextSize::Large,
            tray_idle_minutes: 0,
            save_transcripts: true,
            ..Settings::default()
        };
        assert_eq!(
            new.changes_from(&old),
            Changes {
                placement: true,
                tray_idle: true,
                ..Changes::default()
            }
        );
        let moved = Settings {
            source: Source::Mic,
            position: Position::Top,
            shortcut: "CTRL+ALT+K".into(),
            ..Settings::default()
        };
        assert_eq!(
            moved.changes_from(&old),
            Changes {
                source: true,
                placement: true,
                shortcut: true,
                tray_idle: false,
            }
        );
    }

    #[test]
    fn a_save_replaces_the_file_rather_than_rewriting_it() {
        use std::os::unix::fs::MetadataExt;
        let path = scratch("atomic");
        Settings::default().save_to(&path).unwrap();
        let before = std::fs::metadata(&path).unwrap().ino();
        let changed = Settings {
            size: TextSize::Large,
            ..Settings::default()
        };
        changed.save_to(&path).unwrap();
        assert_ne!(
            std::fs::metadata(&path).unwrap().ino(),
            before,
            "renamed into place, so no reader saw it truncated"
        );
        assert_eq!(Settings::load_from(&path), changed);
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["gui.json"]);
    }

    #[test]
    fn a_save_through_a_symlink_keeps_the_link() {
        let path = scratch("symlink");
        let dir = path.parent().unwrap();
        let real = dir.join("dotfiles/gui.json");
        Settings::default().save_to(&real).unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();
        let changed = Settings {
            position: Position::Top,
            ..Settings::default()
        };
        changed.save_to(&path).unwrap();
        assert!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(Settings::load_from(&real), changed);
    }

    #[test]
    fn a_failed_save_leaves_the_old_file_and_no_partial() {
        let path = scratch("failed");
        Settings::default().save_to(&path).unwrap();
        let a_directory_in_the_way = path.parent().unwrap().join("blocked.json");
        std::fs::create_dir_all(a_directory_in_the_way.join("inside")).unwrap();
        assert!(
            Settings::default()
                .save_to(&a_directory_in_the_way)
                .is_err()
        );
        let partials = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter(|entry| {
                entry
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".partial")
            })
            .count();
        assert_eq!(partials, 0);
        assert_eq!(Settings::load_from(&path), Settings::default());
    }

    #[test]
    fn a_missing_file_is_the_defaults() {
        assert_eq!(
            Settings::load_from(&scratch("missing")),
            Settings::default()
        );
    }

    #[test]
    fn a_partial_file_keeps_the_rest_at_their_defaults() {
        let path = scratch("partial");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"size": "small"}"#).unwrap();
        let settings = Settings::load_from(&path);
        assert_eq!(settings.size, TextSize::Small);
        assert_eq!(settings.source, Source::Output);
        assert_eq!(settings.shortcut, DEFAULT_SHORTCUT);
        assert_eq!(settings.tray_idle_minutes, DEFAULT_TRAY_IDLE_MINUTES);
        assert_eq!(settings.hide_after_silence_s, DEFAULT_HIDE_AFTER_SILENCE_S);
        assert!(!settings.save_transcripts);
        assert_eq!(settings.open_in, OpenIn::WordProcessor);
        assert_eq!(settings.theme, "system");
    }

    #[test]
    fn open_in_is_written_the_way_the_file_spells_it() {
        let path = scratch("open-in");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"open_in": "text_editor"}"#).unwrap();
        assert_eq!(Settings::load_from(&path).open_in, OpenIn::TextEditor);
    }

    #[test]
    fn pausing_media_is_off_until_the_file_says_so() {
        assert!(!Settings::default().pause_media);
        let path = scratch("pause-media");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"pause_media": true}"#).unwrap();
        assert!(Settings::load_from(&path).pause_media);
    }

    #[test]
    fn the_vocabulary_is_one_term_per_line_read_the_way_the_server_reads_it() {
        let path = scratch("vocabulary").with_file_name("vocabulary.txt");
        assert!(vocabulary::load_from(&path).is_empty());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "# names\nKubernetes\n\n  vino   Whisper \nkubernetes\n<|endoftext|>\n",
        )
        .unwrap();
        assert_eq!(vocabulary::load_from(&path), ["Kubernetes", "vino Whisper"]);
    }

    #[test]
    fn adding_a_term_appends_it_once_and_keeps_the_comments() {
        let path = scratch("vocabulary-add").with_file_name("vocabulary.txt");
        assert!(vocabulary::add_to(&path, " Saoirse  Ronan ").unwrap());
        assert!(!vocabulary::add_to(&path, "saoirse ronan").unwrap());
        assert!(!vocabulary::add_to(&path, "  ").unwrap());
        assert!(!vocabulary::add_to(&path, "# not a term").unwrap());
        std::fs::write(&path, "# mine\nSaoirse Ronan").unwrap();
        assert!(vocabulary::add_to(&path, "Kubernetes").unwrap());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# mine\nSaoirse Ronan\nKubernetes\n"
        );
    }

    #[test]
    fn a_full_vocabulary_takes_no_more() {
        let path = scratch("vocabulary-full").with_file_name("vocabulary.txt");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let full: String = (0..vocabulary::MAX_TERMS)
            .map(|n| format!("t{n}\n"))
            .collect();
        std::fs::write(&path, full).unwrap();
        assert!(!vocabulary::add_to(&path, "one more").unwrap());
    }

    #[test]
    fn removing_a_term_drops_every_spelling_of_it_and_nothing_else() {
        let path = scratch("vocabulary-remove").with_file_name("vocabulary.txt");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "# mine\nKubernetes\nSaoirse\nkubernetes\n").unwrap();
        vocabulary::remove_from(&path, "Kubernetes").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# mine\nSaoirse\n");
    }

    #[test]
    fn spacing_between_dictations_is_off_until_the_file_says_so() {
        assert!(!Settings::default().smart_spacing);
        let path = scratch("smart-spacing");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"smart_spacing": true}"#).unwrap();
        assert!(Settings::load_from(&path).smart_spacing);
    }

    #[test]
    fn saving_transcripts_is_off_until_the_file_says_so() {
        assert!(!Settings::default().save_transcripts);
        let path = scratch("transcripts");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"save_transcripts": true}"#).unwrap();
        assert!(Settings::load_from(&path).save_transcripts);
    }

    #[test]
    fn the_tray_idle_time_is_read_from_the_file() {
        let path = scratch("tray-idle");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"tray_idle_minutes": 0}"#).unwrap();
        assert_eq!(Settings::load_from(&path).tray_idle_minutes, 0);
    }

    #[test]
    fn captions_hide_after_fifteen_seconds_of_silence_unless_the_file_says_otherwise() {
        assert_eq!(Settings::default().hide_after_silence_s, 15);
        let path = scratch("hide-after");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"hide_after_silence_s": 0}"#).unwrap();
        assert_eq!(Settings::load_from(&path).hide_after_silence_s, 0);
    }

    #[test]
    fn a_corrupt_file_does_not_stop_captions() {
        let path = scratch("corrupt");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default());
    }

    #[test]
    fn speech_matches_the_file_the_server_reads() {
        let path = scratch("speech");
        let speech = Speech {
            language: Language::Fr,
            task: Task::Translate,
            model: SpeechModel::Canary,
        };
        speech.save_to(&path).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path)
                .unwrap()
                .replace([' ', '\n'], ""),
            r#"{"language":"fr","task":"translate","model":"canary-1b-v2"}"#
        );
        assert_eq!(Speech::load_from(&path, SpeechModel::default()), speech);
    }

    #[test]
    fn a_file_with_no_model_is_the_unsaved_one() {
        let path = scratch("speech-no-model");
        std::fs::write(&path, r#"{"language":"fr","task":"translate"}"#).unwrap();
        let whisper = Speech::load_from(&path, SpeechModel::Whisper);
        assert_eq!(
            (whisper.model, whisper.language, whisper.task),
            (SpeechModel::Whisper, Language::Fr, Task::Translate)
        );
        let cohere = Speech::load_from(&path, SpeechModel::Cohere);
        assert_eq!(cohere.model, SpeechModel::Cohere);
    }

    #[test]
    fn an_exported_whisper_outranks_the_default() {
        assert_eq!(SpeechModel::default(), SpeechModel::Cohere);
        for name in ["whisper-small.en-ov-stateful", "whisper-small-ov"] {
            let models = scratch(&format!("unsaved-{name}"));
            assert_eq!(SpeechModel::unsaved(&models), SpeechModel::Cohere);
            std::fs::create_dir_all(models.join(name)).unwrap();
            std::fs::write(models.join(name).join("openvino_encoder_model.xml"), "").unwrap();
            assert_eq!(SpeechModel::unsaved(&models), SpeechModel::Whisper);
        }
    }

    #[test]
    fn an_unknown_model_is_the_unsaved_one_and_keeps_the_language() {
        let path = scratch("speech-unknown-model");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{"language":"de","task":"transcribe","model":"parakeet"}"#,
        )
        .unwrap();
        let speech = Speech::load_from(&path, SpeechModel::Whisper);
        assert_eq!(
            (speech.model, speech.language),
            (SpeechModel::Whisper, Language::De)
        );
    }

    #[test]
    fn a_language_the_model_lacks_is_english_like_the_server() {
        let path = scratch("speech-model-language");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"language":"it","model":"whisper-small"}"#).unwrap();
        assert_eq!(
            Speech::load_from(&path, SpeechModel::default()),
            Speech {
                model: SpeechModel::Whisper,
                ..Speech::default()
            }
        );
        std::fs::write(&path, r#"{"language":"auto","model":"canary-1b-v2"}"#).unwrap();
        assert_eq!(
            Speech::load_from(&path, SpeechModel::default()),
            Speech {
                model: SpeechModel::Canary,
                ..Speech::default()
            }
        );
        std::fs::write(&path, r#"{"language":"it","model":"canary-1b-v2"}"#).unwrap();
        assert_eq!(
            Speech::load_from(&path, SpeechModel::default()).language,
            Language::It
        );
    }

    #[test]
    fn canary_keeps_auto_only_to_translate() {
        let translate = Speech {
            language: Language::Auto,
            task: Task::Translate,
            model: SpeechModel::Canary,
        };
        assert_eq!(translate.normalised(), translate);
        let transcribe = Speech {
            task: Task::Transcribe,
            ..translate
        };
        assert_eq!(
            transcribe.normalised(),
            Speech {
                model: SpeechModel::Canary,
                ..Speech::default()
            }
        );
    }

    #[test]
    fn every_whisper_language_is_offered_by_every_model() {
        for model in SpeechModel::ALL {
            for language in Language::WHISPER {
                assert!(
                    model.languages().contains(&language),
                    "{model:?} {language:?}"
                );
            }
        }
    }

    #[test]
    fn cohere_detects_the_language_and_never_translates() {
        let speech = Speech {
            language: Language::Auto,
            task: Task::Translate,
            model: SpeechModel::Cohere,
        };
        let kept = speech.normalised();
        assert_eq!(
            (kept.language, kept.task),
            (Language::Auto, Task::Transcribe)
        );
        let path = scratch("speech-cohere");
        kept.save_to(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""cohere-transcribe-2.0-nano""#), "{text}");
        assert_eq!(Speech::load_from(&path, SpeechModel::default()), kept);
    }

    #[test]
    fn speech_falls_back_to_english_like_the_server() {
        let path = scratch("speech-bad");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        assert_eq!(
            Speech::load_from(&path, SpeechModel::default()),
            Speech::default()
        );
        std::fs::write(&path, r#"{"language": "xx"}"#).unwrap();
        assert_eq!(
            Speech::load_from(&path, SpeechModel::default()),
            Speech::default()
        );
        std::fs::write(&path, r#"{"language": "en", "task": "translate"}"#).unwrap();
        assert_eq!(
            Speech::load_from(&path, SpeechModel::default()),
            Speech::default()
        );
    }

    #[test]
    fn choosing_english_drops_translate() {
        let speech = Speech {
            language: Language::En,
            task: Task::Translate,
            model: SpeechModel::Whisper,
        };
        assert_eq!(speech.normalised().task, Task::Transcribe);
    }

    #[test]
    fn cleanup_is_off_until_the_file_says_otherwise() {
        assert!(!Cleanup::default().enabled);
        let path = scratch("cleanup-partial");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"enabled": true}"#).unwrap();
        let loaded = Cleanup::load_from(&path);
        assert!(loaded.enabled);
        assert_eq!(loaded.budget_s, DEFAULT_CLEANUP_BUDGET_S);
        assert_eq!(loaded.mode, CleanupMode::Smart);
    }

    #[test]
    fn a_file_from_the_hosted_endpoint_days_still_loads() {
        let path = scratch("cleanup-legacy");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{"enabled": true, "url": "https://api.anthropic.com", "model": "m", "budget_s": 2.5, "mode": "always"}"#,
        )
        .unwrap();
        let loaded = Cleanup::load_from(&path);
        assert!(loaded.enabled);
        assert_eq!(loaded.budget_s, 2.5);
        assert_eq!(loaded.mode, CleanupMode::Always);
    }

    #[test]
    fn cleanup_matches_the_file_the_dictation_process_reads() {
        let path = scratch("cleanup");
        let cleanup = Cleanup {
            enabled: true,
            budget_s: 1.5,
            mode: CleanupMode::Always,
        };
        cleanup.save_to(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        for key in ["enabled", "budget_s", "mode"] {
            assert!(text.contains(&format!("\"{key}\"")), "{key}");
        }
        for gone in ["url", "model"] {
            assert!(!text.contains(&format!("\"{gone}\"")), "{gone}");
        }
        assert_eq!(Cleanup::load_from(&path), cleanup);
    }

    #[test]
    fn sources_are_named_the_way_the_caption_cli_takes_them() {
        assert_eq!(Source::parse("output"), Some(Source::Output));
        assert_eq!(Source::parse("mic"), Some(Source::Mic));
        assert_eq!(Source::parse("both"), Some(Source::Both));
        assert_eq!(Source::parse("speakers"), None);
    }

    #[test]
    fn echo_cancellation_is_auto_unless_the_file_says_otherwise() {
        assert_eq!(Settings::default().echo_cancel, EchoCancel::Auto);
        let path = scratch("echo-cancel");
        std::fs::write(&path, r#"{"echo_cancel": "off"}"#).unwrap();
        assert_eq!(Settings::load_from(&path).echo_cancel, EchoCancel::Off);
        for mode in EchoCancel::ALL {
            assert_eq!(
                serde_json::to_string(&mode).unwrap(),
                format!("\"{}\"", mode.as_arg())
            );
        }
    }

    #[test]
    fn the_sessions_entry_is_there_only_while_shown() {
        let data = scratch("sessions-entry").parent().unwrap().join("data");
        let gui = Path::new("/home/me/.local/bin/vinowhisper-gui");
        assert!(!sessions_entry_shown_in(&data));
        show_sessions_entry_in(&data, true, gui).unwrap();
        assert!(sessions_entry_shown_in(&data));
        let entry = std::fs::read_to_string(sessions_entry_in(&data)).unwrap();
        assert!(entry.contains("Exec=/home/me/.local/bin/vinowhisper-gui --sessions\n"));
        assert!(entry.contains(&format!("Icon={APP_ICON}\n")));
        assert!(!entry.contains("NoDisplay"));
        show_sessions_entry_in(&data, false, gui).unwrap();
        assert!(!sessions_entry_shown_in(&data));
        show_sessions_entry_in(&data, false, gui).unwrap();
    }

    #[test]
    fn exec_paths_with_spaces_are_quoted() {
        assert_eq!(
            exec_arg("/opt/vino whisper/gui"),
            "\"/opt/vino whisper/gui\""
        );
        assert_eq!(exec_arg("/bin/100%"), "/bin/100%%");
    }

    #[test]
    fn an_exec_argument_with_nothing_reserved_is_left_bare() {
        assert_eq!(
            exec_arg("/usr/bin/vinowhisper-gui"),
            "/usr/bin/vinowhisper-gui"
        );
        assert_eq!(exec_arg("--sessions"), "--sessions");
        assert_eq!(exec_arg("a=b,c:d@e+f"), "a=b,c:d@e+f");
    }

    #[test]
    fn every_character_the_desktop_entry_spec_reserves_quotes_the_argument() {
        for reserved in " \t\n\"'\\><~|&;$*?#()`".chars() {
            let quoted = exec_arg(&format!("a{reserved}b"));
            assert!(
                quoted.starts_with('"') && quoted.ends_with('"'),
                "{reserved:?} gave {quoted}"
            );
        }
    }

    #[test]
    fn quoted_exec_arguments_escape_what_the_shell_and_the_key_file_would_read() {
        assert_eq!(exec_arg("say \"hi\""), "\"say \\\\\"hi\\\\\"\"");
        assert_eq!(exec_arg("a$b"), "\"a\\\\$b\"");
        assert_eq!(exec_arg("a`b"), "\"a\\\\`b\"");
        assert_eq!(exec_arg("a\\b"), "\"a\\\\\\\\b\"");
        assert_eq!(exec_arg("50% off"), "\"50%% off\"");
        assert_eq!(exec_arg("it's"), "\"it's\"");
    }

    #[test]
    fn an_xdg_directory_is_used_as_given_even_when_relative() {
        let home = Path::new("/home/u");
        assert_eq!(
            xdg_dir_from(Some("/elsewhere/config".into()), home, ".config"),
            PathBuf::from("/elsewhere/config")
        );
        assert_eq!(
            xdg_dir_from(Some("relative/config".into()), home, ".config"),
            PathBuf::from("relative/config")
        );
    }

    #[test]
    fn an_unset_or_empty_xdg_directory_falls_back_under_home() {
        let home = Path::new("/home/u");
        assert_eq!(
            xdg_dir_from(None, home, ".config"),
            PathBuf::from("/home/u/.config")
        );
        assert_eq!(
            xdg_dir_from(Some("".into()), home, ".local/state"),
            PathBuf::from("/home/u/.local/state")
        );
    }

    #[test]
    fn server_device_round_trips_and_defaults_to_auto() {
        let path = scratch("server").with_file_name("server.json");
        assert_eq!(
            Server::load_from(&path),
            Server {
                device: Device::Auto
            }
        );

        for device in Device::ALL {
            let server = Server { device };
            server.save_to(&path).unwrap();
            let raw = std::fs::read_to_string(&path).unwrap();
            assert!(raw.contains(&format!("\"device\": \"{}\"", device.as_str())));
            assert_eq!(Server::load_from(&path), server);
        }

        std::fs::write(&path, r#"{"device": "gpu"}"#).unwrap();
        assert_eq!(
            Server::load_from(&path),
            Server {
                device: Device::Gpu
            }
        );

        std::fs::write(&path, r#"{"device": "bogus"}"#).unwrap();
        assert_eq!(
            Server::load_from(&path),
            Server {
                device: Device::Auto
            }
        );

        std::fs::write(&path, "not json").unwrap();
        assert_eq!(
            Server::load_from(&path),
            Server {
                device: Device::Auto
            }
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
