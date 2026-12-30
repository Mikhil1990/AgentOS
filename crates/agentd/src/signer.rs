//! The name under the user's mails (D93). The user gives it in Settings or in the request. The name of
//! the login on this computer is not one: the model signed with it, so it is taken out of a mail.

use std::path::PathBuf;
use std::sync::Mutex;

use crate::aside::guard;

const MAX: usize = 80;

pub struct Signer {
    file: PathBuf,
    now: Mutex<String>,
}

/// The name of the login.
pub fn computer() -> String {
    std::env::var("USER").unwrap_or_else(|_| "user".into())
}

fn words(t: &str) -> Vec<String> {
    // "don't" is one word.
    t.replace(['\'', '’'], "").split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

fn one_line(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Signer {
    pub fn new(file: PathBuf) -> Signer {
        let now = one_line(&std::fs::read_to_string(&file).unwrap_or_default());
        Signer { file, now: now.into() }
    }

    pub fn get(&self) -> String {
        guard(&self.now).clone()
    }

    /// An empty one takes it back.
    pub fn set(&self, name: &str) -> Result<(), String> {
        let name = one_line(name);
        if name.chars().count() > MAX || name.chars().any(char::is_control) {
            return Err(format!("a name has at most {MAX} characters"));
        }
        std::fs::write(&self.file, format!("{name}\n")).map_err(|e| format!("{}: {e}", self.file.display()))?;
        *guard(&self.now) = name;
        Ok(())
    }

    /// Takes a signature out of a new mail that nobody gave, and puts the user's name under an open greeting.
    /// So Claude never needs to know the name.
    pub fn clean(&self, args: &mut [(String, String)], request: &str) {
        if let Some((_, body)) = args.iter_mut().find(|(k, _)| k == "body") {
            let name = self.get();
            *body = signed(unsigned(body, &computer(), &name, request), &name);
        }
    }
}

/// The last line of a mail when the name is missing.
const GREETINGS: [&str; 24] = [
    "best", "best regards", "kind regards", "warm regards", "regards", "best wishes", "all the best", "thanks", "many thanks", "thank you", "cheers", "sincerely", "yours sincerely", "yours", "love",
    "viele grüße", "liebe grüße", "beste grüße", "mit freundlichen grüßen", "freundliche grüße", "grüße", "gruß", "cordialement", "saludos",
];

fn signed(body: String, given: &str) -> String {
    let last = words(body.trim_end().lines().last().unwrap_or("")).join(" ");
    if given.is_empty() || !GREETINGS.contains(&last.as_str()) { body } else { format!("{}\n{given}", body.trim_end()) }
}

/// The text without a last line, or the last words behind a comma, that is only the name of the login or a
/// gap to fill in ("[Your name]"). A name that the user gave stays.
fn unsigned(body: &str, login: &str, given: &str, request: &str) -> String {
    let text = body.trim_end();
    let from = text.rfind('\n').map_or(0, |i| i + 1);
    let last = &text[from..];
    let (at, name) = match last.rfind(',') {
        Some(i) if !words(&last[i + 1..]).is_empty() => (from + i + 1, &last[i + 1..]),
        _ => (from, last),
    };
    let (name, login, known) = (words(name), words(login), [words(given), words(request)]);
    let gap = name == ["your", "name"] || name == ["name"] || name == ["user"];
    // "Tell Ann that Mik comes": also a name in the request is one that the user gave.
    let theirs = known.iter().any(|k| !name.is_empty() && k.windows(name.len()).any(|w| w == name));
    if name.is_empty() || (theirs && !gap) || !(gap || name.iter().all(|w| login.contains(w))) {
        return body.to_string();
    }
    // "I met Jo, t" is no signature: it stands alone, or behind a short greeting.
    if at > from && last[..at - from].split_whitespace().count() > 4 {
        return body.to_string();
    }
    text[..at].trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_name_that_was_given_stands_under_a_mail() {
        let go = |b: &str, given: &str, request: &str| unsigned(b, "ann-lee", given, request);
        for (b, want) in [
            ("Hi Bo,\n\nI come.\n\nBest,\nAnn", "Hi Bo,\n\nI come.\n\nBest,"),
            ("Hi Bo,\nI come.\nBest regards, Ann Lee\n", "Hi Bo,\nI come.\nBest regards,"),
            ("I come.\n- ann-lee", "I come."),
            ("I come.\nBest,\n[Your Name]", "I come.\nBest,"),
        ] {
            assert_eq!(go(b, "", "Write to Bo"), want);
        }
        for b in ["Hi Bo,\n\nI come.", "I come.\nBest,\nClaire", "The guests are Bo, Claire and also, Ann", "Best,", "", "Ann comes."] {
            assert_eq!(go(b, "", "Write to Bo"), b);
        }
        assert_eq!(go("Best,\nAnn Lee", "Ann Lee", "x"), "Best,\nAnn Lee");
        assert_eq!(go("Best,\nAnn", "", "Write to Bo and sign with Ann."), "Best,\nAnn");
        assert_eq!(unsigned("Best,\nT", "t", "", "Answer Timo's mail"), "Best,");
        assert_eq!(unsigned("Bis dann, T", "t", "Tina", "x"), "Bis dann,");
    }

    #[test]
    fn a_given_name_is_put_under_the_greeting() {
        for (b, want) in [("I come.\n\nBest regards", "I come.\n\nBest regards\nAnn Lee"), ("Bis dann.\nViele Grüße,\n", "Bis dann.\nViele Grüße,\nAnn Lee"), ("Best,\nAunt Jo", "Best,\nAunt Jo"), ("I come. Thanks for all the best", "I come. Thanks for all the best"), ("", "")] {
            assert_eq!(signed(b.into(), "Ann Lee"), want);
        }
        assert_eq!(signed("Best,".into(), ""), "Best,");
    }

    #[test]
    fn the_name_is_kept() {
        let h = crate::tests::home();
        let s = Signer::new(h.0.join("name"));
        assert_eq!(s.get(), "");
        s.set(" Ann \n Lee ").unwrap();
        assert!(s.set(&"x".repeat(200)).is_err());
        assert_eq!(Signer::new(h.0.join("name")).get(), "Ann Lee");
        s.set("").unwrap();
        assert_eq!(Signer::new(h.0.join("name")).get(), "");
    }
}
