//! The daily update reminder, off until it is turned on in Settings.

use std::collections::HashMap;
use std::time::Duration;

use vino_ui::App;
use vino_ui::update::Daily;
use zbus::zvariant::Value;

use crate::APP_ID;
use crate::settings::upgrade::{Upgrade, upgrade};
use crate::settings::version::VERSION;

/// Once login has settled.
pub const FIRST_LOOK: Duration = Duration::from_secs(60);
/// Hourly, and online only when a day is over: a day's timer would miss it on a laptop that
/// sleeps.
pub const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);

/// A newer release, if there is one. Blocks on the network at most once a day.
pub fn look() -> Option<String> {
    Daily::new(App::Whisper).look(App::Whisper, VERSION)
}

/// The command for installing with nobody there, if this install has one.
pub fn unasked() -> Option<Vec<String>> {
    without_password(upgrade())
}

fn without_password(upgrade: Option<Upgrade>) -> Option<Vec<String>> {
    upgrade
        .filter(|upgrade| !upgrade.asks_for_password)
        .map(|upgrade| upgrade.command)
}

/// True once per release: `install` it now.
pub fn first_try(tag: &str) -> bool {
    Daily::new(App::Whisper).first_try(tag)
}

/// On success the installer restarts this tray, so what comes back is a failure.
pub fn install(command: &[String], tag: &str) {
    if let Err(why) = Daily::new(App::Whisper).install_unasked(command, tag) {
        eprintln!("[vinowhisper-tray] could not install {tag}: {why}");
        notify(tag);
    }
}

/// One notification per release, best effort.
pub fn notify(tag: &str) {
    if Daily::new(App::Whisper).first_notice(tag)
        && let Err(err) = async_io::block_on(send(tag))
    {
        eprintln!("[vinowhisper-tray] could not send the update notification: {err}");
    }
}

async fn send(tag: &str) -> zbus::Result<()> {
    let session = zbus::Connection::session().await?;
    let hints: HashMap<&str, Value> = HashMap::from([
        ("desktop-entry", Value::from(APP_ID)),
        ("urgency", Value::U8(0)),
    ]);
    session
        .call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &(
                "vinoWhisper",
                0u32,
                APP_ID,
                format!("vinoWhisper {tag} is available"),
                "See what's new and update in Settings, About.",
                Vec::<&str>::new(),
                hints,
                -1i32,
            ),
        )
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_install_that_may_ask_for_a_password_is_never_run_unasked() {
        let with = |asks_for_password| Upgrade {
            command: vec!["up".into()],
            asks_for_password,
        };
        assert_eq!(without_password(Some(with(false))), Some(vec!["up".into()]));
        assert_eq!(without_password(Some(with(true))), None);
        assert_eq!(without_password(None), None);
    }
}
