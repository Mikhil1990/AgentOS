//! Light or dark (D88). The user chooses in the window; the choice stands in a small file of its own.
//! The question window hears it from the service, because it is closed to the desktop's settings.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::channel;
use std::time::Duration;

use crate::aside::guard;

pub const LOOKS: [&str; 3] = ["system", "light", "dark"];

pub struct Look {
    file: PathBuf,
    now: Mutex<&'static str>,
}

fn known(t: &str) -> Option<&'static str> {
    LOOKS.into_iter().find(|l| *l == t.trim())
}

impl Look {
    pub fn new(file: PathBuf) -> Look {
        let now = std::fs::read_to_string(&file).ok().and_then(|t| known(&t)).unwrap_or(LOOKS[0]);
        Look { file, now: now.into() }
    }

    pub fn get(&self) -> &'static str {
        *guard(&self.now)
    }

    pub fn set(&self, look: &str) -> Result<(), String> {
        let l = known(look).ok_or("the look is system, light or dark")?;
        std::fs::write(&self.file, format!("{l}\n")).map_err(|e| format!("{}: {e}", self.file.display()))?;
        *guard(&self.now) = l;
        Ok(())
    }

    pub fn dark(&self) -> bool {
        match self.get() {
            "system" => desktop_is_dark(),
            l => l == "dark",
        }
    }
}

/// Only a clear "dark" counts: GNOME says "default" for its light look. A desktop that does not answer
/// must not hold up a question.
fn desktop_is_dark() -> bool {
    let (out, answer) = channel();
    std::thread::spawn(move || {
        let ask = async || -> Option<u32> {
            let c = zbus::Connection::session().await.ok()?;
            let m = c.call_method(Some("org.freedesktop.portal.Desktop"), "/org/freedesktop/portal/desktop", Some("org.freedesktop.portal.Settings"), "ReadOne", &("org.freedesktop.appearance", "color-scheme")).await.ok()?;
            m.body().deserialize::<zbus::Variant>().ok()?.downcast::<u32>().ok()
        };
        let _ = out.send(zbus::block_on(ask()) == Some(1));
    });
    answer.recv_timeout(Duration::from_secs(1)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_kept() {
        let h = crate::tests::home();
        let l = Look::new(h.0.join("look"));
        assert_eq!(l.get(), "system");
        l.set("dark").unwrap();
        assert!(l.set("pink").is_err() && l.dark());
        assert_eq!(Look::new(h.0.join("look")).get(), "dark");
        std::fs::write(h.0.join("look"), "pink").unwrap();
        assert_eq!(Look::new(h.0.join("look")).get(), "system");
    }
}
