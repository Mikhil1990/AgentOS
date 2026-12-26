//! The vault (D104): the user's own values, saved once under a key in the keyring of the desktop. A model
//! writes `vault:<key>`, and the program puts the value in at the last moment. A secret value never goes
//! to a model, into the history, a note, a log or a command line: wherever it turns up, its key stands.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::Duration;

use agentos_core::types::{Data, Ordered, Outcome, Scalar};
use zbus::{OwnedObjectPath, OwnedVariant};

use crate::aside::guard;
use crate::tool::{MAX_MEMORY, run};

/// Not that of the saved password (D97), which is never read here.
const SERVICE: &str = "agentos-vault";
pub const WORD: &str = "vault:";
/// A shorter secret would also match normal text, so it could not be kept out of it.
/// For a model that reads a page with a secret value in it.
const IN_PLACE: &str = "The page itself has the real secret value and is right: this program shows you vault:<key> in its place.";
pub const MIN_SECRET: usize = 6;
const MAX_KEY: usize = 40;
const MAX_VALUE: usize = 1000;
/// A keyring that asks somebody for its password must not hold a request up.
const LIMIT: Duration = Duration::from_secs(8);
/// So many signs may stand between two letters or digits of a secret: `1234 - 5678`.
const GAP: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Trouble {
    /// There is no keyring program, or it does not answer.
    Missing,
    Locked,
}

impl Trouble {
    pub fn text(self) -> &'static str {
        match self {
            Trouble::Missing => "The keyring of the desktop cannot be reached, so my data cannot be read or saved.",
            Trouble::Locked => "The keyring of the desktop is locked, so my data cannot be read or saved. Unlock it (it opens when you sign in with your password), then try again.",
        }
    }
}

/// An entry as the keyring lists it, without its value.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub key: String,
    pub secret: bool,
    pub locked: bool,
    /// Changes with the entry.
    pub stamp: String,
}

pub trait Keyring: Send + Sync {
    fn list(&self) -> Result<Vec<Item>, Trouble>;
    fn read(&self, key: &str, secret: bool) -> Option<String>;
    fn write(&self, key: &str, secret: bool, value: &str) -> Result<(), Trouble>;
    fn clear(&self, key: &str, secret: bool) -> Result<(), Trouble>;
}

/// The keyring of the desktop. Names come over D-Bus without the values; `secret-tool search` would print
/// them all. Values go through `secret-tool`, over its input and output; it encrypts them on D-Bus.
#[derive(Default)]
pub struct Desktop(Mutex<Option<zbus::Connection>>);

const BUS: &str = "org.freedesktop.secrets";
const PROPS: &str = "org.freedesktop.DBus.Properties";

impl Desktop {
    fn conn(&self) -> Result<zbus::Connection, Trouble> {
        let mut c = guard(&self.0);
        if c.is_none() {
            *c = zbus::block_on(async { zbus::connection::Builder::session().method_timeout(LIMIT).build().await }).ok();
        }
        c.clone().ok_or(Trouble::Missing)
    }

    fn tool(&self, args: &[&str], input: &[u8]) -> Option<Vec<u8>> {
        match run(Command::new("secret-tool").args(args), input, MAX_MEMORY, LIMIT, &AtomicBool::new(false)) {
            Ok((0, out)) => Some(out),
            _ => None,
        }
    }

    /// `secret-tool` would open a window of the desktop and wait.
    fn open(&self) -> Result<(), Trouble> {
        let c = self.conn()?;
        zbus::block_on(async {
            let m = c.call_method(Some(BUS), "/org/freedesktop/secrets", Some("org.freedesktop.Secret.Service"), "ReadAlias", &"default").await.map_err(|_| Trouble::Missing)?;
            let p: OwnedObjectPath = m.body().deserialize().map_err(|_| Trouble::Missing)?;
            if p.as_str() == "/" {
                return Err(Trouble::Missing);
            }
            let m = c.call_method(Some(BUS), &p, Some(PROPS), "Get", &("org.freedesktop.Secret.Collection", "Locked")).await.map_err(|_| Trouble::Missing)?;
            let v: OwnedVariant = m.body().deserialize().map_err(|_| Trouble::Missing)?;
            if bool::try_from(v).unwrap_or(true) { Err(Trouble::Locked) } else { Ok(()) }
        })
    }
}

fn kind(secret: bool) -> &'static str {
    if secret { "secret" } else { "normal" }
}

impl Keyring for Desktop {
    fn list(&self) -> Result<Vec<Item>, Trouble> {
        let c = self.conn()?;
        let l = zbus::block_on(async {
            let m = c.call_method(Some(BUS), "/org/freedesktop/secrets", Some("org.freedesktop.Secret.Service"), "SearchItems", &(HashMap::from([("service", SERVICE)]),)).await.map_err(|_| Trouble::Missing)?;
            let (open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = m.body().deserialize().map_err(|_| Trouble::Missing)?;
            if open.is_empty() && locked.is_empty() {
                // Some keyrings do not tell of locked entries at all.
                return Ok(None);
            }
            let mut l = Vec::new();
            for (p, locked) in open.iter().map(|p| (p, false)).chain(locked.iter().map(|p| (p, true))) {
                // Gone meanwhile, or not readable while it is locked: then it counts as a secret one.
                let m = c.call_method(Some(BUS), p, Some(PROPS), "GetAll", &"org.freedesktop.Secret.Item").await;
                let mut all: HashMap<String, OwnedVariant> = m.ok().and_then(|m| m.body().deserialize().ok()).unwrap_or_default();
                let mut a: HashMap<String, String> = all.remove("Attributes").and_then(|v| v.try_into().ok()).unwrap_or_default();
                let time = all.remove("Modified").and_then(|v| u64::try_from(v).ok()).unwrap_or(0);
                match a.remove("key") {
                    Some(key) if good_key(&key) => l.push(Item { key, secret: a.get("kind").is_none_or(|k| k != "normal"), locked, stamp: format!("{} {time}", p.as_str()) }),
                    _ if locked => l.push(Item { key: String::new(), secret: true, locked, stamp: String::new() }),
                    _ => {}
                }
            }
            Ok(Some(l))
        });
        // Empty, or without a place for entries yet: then nothing is saved.
        match l? {
            Some(l) => Ok(l),
            None if self.open() == Err(Trouble::Locked) => Err(Trouble::Locked),
            None => Ok(Vec::new()),
        }
    }

    fn read(&self, key: &str, secret: bool) -> Option<String> {
        self.tool(&["lookup", "service", SERVICE, "key", key, "kind", kind(secret)], &[]).and_then(|b| String::from_utf8(b).ok())
    }

    fn write(&self, key: &str, secret: bool, value: &str) -> Result<(), Trouble> {
        self.open()?;
        self.tool(&["store", &format!("--label=AgentOS: {key}"), "service", SERVICE, "key", key, "kind", kind(secret)], value.as_bytes()).map(|_| ()).ok_or(Trouble::Missing)
    }

    fn clear(&self, key: &str, secret: bool) -> Result<(), Trouble> {
        self.open()?;
        // It fails when there is no such entry; whoever needs to know looks at the list again.
        let _ = self.tool(&["clear", "service", SERVICE, "key", key, "kind", kind(secret)], &[]);
        Ok(())
    }
}

/// One saved value. No `Debug`: it must not get into a text by mistake.
#[derive(Clone)]
pub struct Entry {
    pub key: String,
    pub secret: bool,
    pub value: String,
    stamp: String,
}

#[derive(Default)]
struct Now {
    entries: Vec<Entry>,
    trouble: Option<Trouble>,
    /// There are secrets that cannot be read, so they could not be found in a text either.
    unread: bool,
    /// Letters and digits of each secret, and its key; the longest first.
    marks: Vec<(Vec<char>, String)>,
}

/// What a text of a model stands for.
#[derive(Debug, PartialEq)]
pub enum Put {
    /// Without a key in it.
    Text(String),
    /// Normal values are in it now; the keys.
    Normal(String, Vec<String>),
    Secret(String),
}

pub struct Vault {
    ring: Box<dyn Keyring>,
    /// One line for each yes of the user to a secret on a site: host, then key. No values.
    sites: PathBuf,
    now: Mutex<Now>,
    /// One change at a time.
    busy: Mutex<()>,
}

fn good_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= MAX_KEY && k.starts_with(|c: char| c.is_ascii_lowercase()) && k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// A key from a name, such as "Notice period *". Empty = none can be made.
pub fn slug(name: &str) -> String {
    let mut k = String::new();
    for c in name.trim().trim_start_matches(WORD).chars() {
        match c {
            'ä' | 'Ä' => k += "ae",
            'ö' | 'Ö' => k += "oe",
            'ü' | 'Ü' => k += "ue",
            'ß' => k += "ss",
            c if c.is_ascii_alphanumeric() => k.push(c.to_ascii_lowercase()),
            '\'' | '’' => {}
            _ if k.ends_with('_') || k.is_empty() => {}
            _ => k.push('_'),
        }
    }
    let k = k.trim_start_matches(|c: char| !c.is_ascii_lowercase());
    let mut k = &k[..k.len().min(MAX_KEY)];
    k = k.trim_end_matches('_');
    if good_key(k) { k.into() } else { String::new() }
}

/// The letters and digits of a text, each with its place. A break inside `gap` ends a match.
fn letters(t: &str) -> Vec<(char, usize, usize, usize)> {
    let b = t.as_bytes();
    let hex = |i: usize, n: usize| t.get(i..i + n).and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32);
    let (mut l, mut gap, mut i) = (Vec::new(), 0, 0);
    while i < b.len() {
        let c = t[i..].chars().next().unwrap_or(' ');
        // How JSON, an address and HTML write a sign.
        let (c, n) = match c {
            '\\' => match b.get(i + 1) {
                Some(b'n' | b't' | b'r') => (' ', 2),
                Some(b'u') => hex(i + 2, 4).map_or((c, 1), |c| (c, 6)),
                _ => (c, 1),
            },
            '%' => hex(i + 1, 2).map_or((c, 1), |c| (if c.is_ascii() { c } else { ' ' }, 3)),
            '&' if t[i..].starts_with("&nbsp;") => (' ', 6),
            '&' if t[i..].starts_with("&#") => t[i..].find(';').filter(|n| *n < 9).and_then(|n| t[i + 2..i + n].parse().ok().and_then(char::from_u32).map(|c| (c, n + 1))).unwrap_or((c, 1)),
            c => (c, c.len_utf8()),
        };
        if c.is_alphanumeric() {
            l.extend(c.to_lowercase().map(|x| (x, i, i + n, gap)));
            gap = 0;
        } else {
            gap = if c == '"' { GAP + 1 } else { gap + 1 };
        }
        i += n;
    }
    l
}

fn bare(t: &str) -> Vec<char> {
    t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// `text` without what stands in `marks`.
fn without(text: &str, marks: &[(Vec<char>, String)]) -> Option<String> {
    if marks.is_empty() {
        return None;
    }
    let l = letters(text);
    let (mut out, mut from, mut i) = (String::new(), 0, 0);
    while i < l.len() {
        let hit = marks.iter().find(|(m, _)| l.len() - i >= m.len() && m.iter().zip(&l[i..]).enumerate().all(|(k, (a, b))| *a == b.0 && (k == 0 || b.3 <= GAP)));
        if let Some((m, key)) = hit {
            out += &text[from..l[i].1];
            out += &format!("{WORD}{key}");
            i += m.len();
            from = l[i - 1].2;
        } else {
            i += 1;
        }
    }
    (from > 0).then(|| out + &text[from..])
}

/// Whole or not at all.
fn put_file(at: &std::path::Path, text: &str) -> Result<(), String> {
    let new = at.with_extension("new");
    std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, at)).map_err(|e| format!("{}: {e}", at.display()))
}

impl Vault {
    pub fn new(ring: Box<dyn Keyring>, sites: PathBuf) -> Vault {
        Vault { ring, sites, now: Mutex::default(), busy: Mutex::default() }
    }

    /// Reads the keyring again: the names always, a value only when its entry is new or was changed.
    pub fn refresh(&self) {
        let _one = guard(&self.busy);
        self.read_again();
    }

    fn read_again(&self) {
        let items = match self.ring.list() {
            Ok(l) => l,
            Err(t) => {
                // What is known already is still taken out of texts.
                let secrets = self.secret_names();
                let mut n = guard(&self.now);
                (n.trouble, n.unread) = (Some(t), secrets.iter().any(|k| !n.marks.iter().any(|m| m.1 == *k)));
                n.entries.clear();
                return;
            }
        };
        let old = guard(&self.now).entries.clone();
        let read = |i: &Item| -> Option<Entry> {
            if let Some(e) = old.iter().find(|e| e.key == i.key && e.secret == i.secret && e.stamp == i.stamp) {
                return Some(e.clone());
            }
            let value = self.ring.read(&i.key, i.secret)?.trim().to_string();
            Some(Entry { key: i.key.clone(), secret: i.secret, value, stamp: i.stamp.clone() })
        };
        let open: Vec<&Item> = items.iter().filter(|i| !i.locked).collect();
        let got: Vec<Option<Entry>> = std::thread::scope(|s| {
            let l: Vec<_> = open.chunks(open.len().div_ceil(8).max(1)).map(|c| s.spawn(move || c.iter().map(|i| read(i)).collect::<Vec<_>>())).collect();
            l.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
        });
        // Secrets that cannot be read now; those that were read before are known.
        let known = |k: &str| guard(&self.now).marks.iter().any(|m| m.1 == k);
        let unread = got.len() < open.len() || got.iter().zip(&open).any(|(e, i)| e.is_none() && i.secret) || items.iter().any(|i| i.locked && i.secret && !known(&i.key));
        if !unread && items.iter().all(|i| !i.locked) {
            self.keep_names(items.iter().filter(|i| i.secret).map(|i| i.key.as_str()).collect());
        }
        let mut entries: Vec<Entry> = got.into_iter().flatten().filter(|e| !e.value.is_empty()).collect();
        // Twice the same key: the secret one counts.
        entries.sort_by(|a, b| a.key.cmp(&b.key).then(b.secret.cmp(&a.secret)));
        entries.dedup_by(|b, a| a.key == b.key);
        let mut marks: Vec<_> = entries.iter().filter(|e| e.secret).map(|e| (bare(&e.value), e.key.clone())).filter(|m| m.0.len() >= MIN_SECRET).collect();
        marks.sort_by_key(|m| std::cmp::Reverse(m.0.len()));
        let mut n = guard(&self.now);
        n.trouble = items.iter().any(|i| i.locked).then_some(Trouble::Locked);
        n.unread = unread;
        if unread || n.trouble.is_some() {
            // Those of before the lock are still found.
            marks.extend(std::mem::take(&mut n.marks).into_iter().filter(|m| !marks.iter().any(|x| x.0 == m.0)).collect::<Vec<_>>());
            marks.sort_by_key(|m| std::cmp::Reverse(m.0.len()));
        }
        (n.entries, n.marks) = (entries, marks);
    }

    pub fn trouble(&self) -> Option<Trouble> {
        guard(&self.now).trouble
    }

    /// Secrets are there that cannot be found in a text now, so no page may be read.
    pub fn blind(&self) -> bool {
        guard(&self.now).unread
    }

    pub fn all(&self) -> Vec<Entry> {
        guard(&self.now).entries.clone()
    }

    pub fn get(&self, key: &str) -> Option<Entry> {
        guard(&self.now).entries.iter().find(|e| e.key == key).cloned()
    }

    /// The key of a normal value that is exactly this text.
    pub fn key_for(&self, text: &str) -> Option<String> {
        let t = text.trim().to_lowercase();
        guard(&self.now).entries.iter().find(|e| !e.secret && !t.is_empty() && e.value.to_lowercase() == t).map(|e| e.key.clone())
    }

    /// The window writes a secret itself; this is also for the file that the user takes over.
    pub fn set(&self, key: &str, secret: bool, value: &str) -> Result<(), String> {
        let value = value.trim();
        if !good_key(key) {
            return Err("A key has 1 to 40 small letters, digits and _, and begins with a letter.".into());
        }
        if value.is_empty() || value.chars().count() > MAX_VALUE || value.contains(WORD) {
            return Err(format!("A value has 1 to {MAX_VALUE} characters."));
        }
        if secret && bare(value).len() < MIN_SECRET {
            return Err(format!("A secret value needs at least {MIN_SECRET} letters or digits."));
        }
        let _one = guard(&self.busy);
        let done = self.ring.write(key, secret, value).and_then(|()| self.ring.clear(key, !secret));
        guard(&self.now).entries.retain(|e| e.key != key);
        self.read_again();
        done.map_err(|t| t.text().to_string())
    }

    /// The window wrote this secret: is it there now?
    pub fn written(&self, key: &str) -> bool {
        let _one = guard(&self.busy);
        guard(&self.now).entries.retain(|e| e.key != key);
        self.read_again();
        self.get(key).is_some_and(|e| e.secret && bare(&e.value).len() >= MIN_SECRET)
    }

    pub fn remove(&self, key: &str) -> Result<bool, String> {
        self.ask_again(key)?;
        let _one = guard(&self.busy);
        let there = self.get(key).is_some();
        let done = [false, true].iter().try_for_each(|s| self.ring.clear(key, *s));
        self.read_again();
        done.map_err(|t| t.text().to_string())?;
        Ok(there && self.get(key).is_none())
    }

    // ---------- which site may get which secret ----------

    fn yeses(&self) -> BTreeSet<(String, String)> {
        std::fs::read_to_string(&self.sites).unwrap_or_default().lines().filter_map(|l| l.split_once(' ')).map(|(h, k)| (h.into(), k.trim().into())).collect()
    }

    /// The names of the secret keys. A locked keyring may not even tell that it has any.
    fn secret_names(&self) -> BTreeSet<String> {
        std::fs::read_to_string(self.sites.with_file_name("vault-secrets")).unwrap_or_default().lines().map(String::from).collect()
    }

    fn keep_names(&self, l: BTreeSet<&str>) {
        let old = self.secret_names();
        if !old.iter().map(String::as_str).eq(l.iter().copied()) {
            let _ = put_file(&self.sites.with_file_name("vault-secrets"), &l.iter().map(|k| format!("{k}\n")).collect::<String>());
        }
    }

    pub fn may(&self, host: &str, key: &str) -> bool {
        self.yeses().contains(&(host.to_string(), key.to_string()))
    }

    pub fn sites_of(&self, key: &str) -> Vec<String> {
        self.yeses().into_iter().filter(|y| y.1 == key).map(|y| y.0).collect()
    }

    pub fn allow(&self, l: &[(String, String)]) -> Result<(), String> {
        let _one = guard(&self.busy);
        let mut all = self.yeses();
        all.extend(l.iter().cloned());
        self.keep(&all)
    }

    /// Forgets the yes for all sites.
    pub fn ask_again(&self, key: &str) -> Result<(), String> {
        let _one = guard(&self.busy);
        let mut all = self.yeses();
        let n = all.len();
        all.retain(|y| y.1 != key);
        if all.len() == n { Ok(()) } else { self.keep(&all) }
    }

    fn keep(&self, all: &BTreeSet<(String, String)>) -> Result<(), String> {
        put_file(&self.sites, &all.iter().map(|(h, k)| format!("{h} {k}\n")).collect::<String>())
    }

    // ---------- texts ----------

    /// No secret value stands in what comes back.
    pub fn hide(&self, text: &str) -> String {
        without(text, &guard(&self.now).marks).unwrap_or_else(|| text.to_string())
    }

    pub fn clean(&self, o: &mut Outcome) {
        if guard(&self.now).marks.is_empty() {
            return;
        }
        for t in [&mut o.error, &mut o.changed, &mut o.undo, &mut o.text, &mut o.hint, &mut o.approval].into_iter().flatten() {
            *t = self.hide(t);
        }
        if let Some(Data::Rows(rows)) = &mut o.data {
            for Ordered(r) in rows {
                for (_, v) in r {
                    // A number can be one too.
                    let (old, is_text) = (v.to_string(), matches!(v, Scalar::Text(_)));
                    let new = self.hide(&old);
                    if is_text || new != old {
                        *v = Scalar::Text(new);
                    }
                }
            }
        }
        // Else a model takes the page for wrong, and does not send it.
        let names: Vec<String> = guard(&self.now).marks.iter().map(|m| format!("{WORD}{}", m.1)).collect();
        let has = |t: &str| names.iter().any(|n| t.contains(n.as_str()));
        let rows = matches!(&o.data, Some(Data::Rows(l)) if l.iter().any(|r| r.0.iter().any(|(_, v)| matches!(v, Scalar::Text(t) if has(t)))));
        if o.ok && (rows || o.text.as_deref().is_some_and(has)) && !o.hint.as_deref().is_some_and(|h| h.contains(IN_PLACE)) {
            o.hint = Some([o.hint.take().unwrap_or_default().as_str(), IN_PLACE].join(" ").trim().to_string());
        }
    }

    /// Reads `vault:<key>` in a text for a page. `Err` = why it cannot be used, for the model.
    pub fn put(&self, text: &str) -> Result<Put, String> {
        if !text.contains(WORD) {
            return Ok(Put::Text(text.into()));
        }
        let (mut out, mut keys, mut rest) = (String::new(), Vec::new(), text);
        while let Some(i) = rest.find(WORD) {
            let after = &rest[i + WORD.len()..];
            let n = after.bytes().take_while(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_').count();
            let key = &after[..n];
            let Some(e) = self.get(key) else {
                if let Some(t) = self.trouble() {
                    return Err(format!("{} Tell the user.", t.text()));
                }
                let there = self.all().iter().map(|e| e.key.clone()).collect::<Vec<_>>().join(", ");
                return Err(format!("There is no saved value with the key {key}. {} Call ask when none fits.", if there.is_empty() { "None is saved yet.".into() } else { format!("The keys are: {there}.") }));
            };
            if e.secret {
                if text.trim() != format!("{WORD}{key}") {
                    return Err(format!("{WORD}{key} is secret: it must be the whole value of a field, with nothing else beside it."));
                }
                return Ok(Put::Secret(e.key));
            }
            out += &rest[..i];
            out += &e.value;
            keys.push(e.key);
            rest = &after[n..];
        }
        Ok(Put::Normal(out + rest, keys))
    }

    /// The keys, for a model. Empty = there are none.
    pub fn block(&self) -> String {
        let l = self.all();
        let of = |secret: bool| l.iter().filter(|e| e.secret == secret).map(|e| e.key.as_str()).collect::<Vec<_>>().join(", ");
        if l.is_empty() {
            return String::new();
        }
        let mut out = "MY DATA\nThe user has saved these values. To put one into a page, write vault:<key> as the value in page.fill or page.type, such as e5 = vault:city; this program puts in the real value. Look here before you call ask. Only when you need the words of a value, as to choose a line of a list, read it with vault.get.".to_string();
        for (secret, name) in [(false, "Keys"), (true, "Secret keys (they are never shown to you)")] {
            let k = of(secret);
            if !k.is_empty() {
                out += &format!("\n{name}: {k}");
            }
        }
        out
    }
}

// ---------- which answers may be saved ----------

fn has(t: &str, l: &[&str]) -> bool {
    let t = t.to_lowercase();
    l.iter().any(|x| t.contains(x))
}

/// A declaration or a consent. It is given each time anew, and never comes from the vault.
pub fn declares(t: &str) -> bool {
    has(t, &["confirm", "declar", "consent", "agree", "certify", "accept", "acknowledge", "terms", "privacy", "data protection", "true and", "have read", "marketing", "newsletter", "sharing", "share my", "job alert", "einverstanden", "bestätig", "zustimm", "datenschutz", "akzept", "einwillig", "send it", "submit", "absenden"])
}

/// A button that sends a form, or gives something in the user's name. By its words, so one with other words is not found.
pub fn sends(label: &str) -> bool {
    let w: Vec<String> = label.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).collect();
    let l = ["send", "submit", "apply", "finish", "complete", "confirm", "order", "buy", "pay", "purchase", "book", "publish", "post", "register", "absenden", "abschicken", "senden", "einreichen", "bewerben", "bestellen", "kaufen", "bezahlen", "buchen", "registrieren", "envoyer", "soumettre", "postuler"];
    declares(label) || w.iter().any(|w| l.contains(&w.as_str())) && !w.iter().any(|w| ["filter", "filters", "code"].contains(&w.as_str()))
}

/// A button that makes an account in the user's name (D113).
pub fn makes_account(label: &str) -> bool {
    let w: Vec<String> = label.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    let l = format!(" {} ", w.join(" "));
    ["sign up", "signup", "create account", "create an account", "create your account", "create my account", "create profile", "join now", "konto erstellen", "konto anlegen", "créer un compte"].iter().any(|p| l.contains(&format!(" {p} ")))
}

/// What only the user can say: a model may not work it out from other data (D106).
pub fn personal(t: &str) -> Option<&'static str> {
    let t = t.replace('_', " ");
    let w: Vec<String> = parts(&t);
    let is = |l: &[&str]| w.iter().any(|w| l.contains(&w.as_str()));
    if has(&t, &["work permit", "sponsor", "right to work", "authorized to work", "authorised to work", "work authori", "allowed to work", "eligible to work", "legally", "arbeitserlaubnis"]) || is(&["visa", "visum", "permit"]) {
        return Some("permit");
    }
    if has(&t, &["salary", "compensation", "remuneration", "gehalt"]) || is(&["ctc", "pay", "wage", "wages"]) {
        return Some("pay");
    }
    (has(&t, &["disabilit", "disabled", "medical", "illness", "pregnan", "behinderung", "gesundheit"]) || is(&["health", "healthy"])).then_some("health")
}

fn parts(t: &str) -> Vec<String> {
    t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// The keys in a value that a model wrote.
pub fn keys_in(text: &str) -> Vec<String> {
    text.split(WORD).skip(1).map(|t| t.chars().take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_').collect()).collect()
}

/// Was the value with this key saved for what the field asks? Told by the words; `yes_no` = the value is only that.
pub fn fits(key: &str, asks: &str, yes_no: bool) -> bool {
    let (k, a) = (parts(&key.replace('_', " ")), parts(asks));
    let is = |w: &[String], l: &[&str]| w.iter().any(|w| l.contains(&w.as_str()));
    let (now, then) = (["current", "present", "last"], ["expected", "desired", "minimum"]);
    let other = is(&k, &now) && is(&a, &then) && !is(&a, &now) || is(&k, &then) && is(&a, &now) && !is(&a, &then);
    let stem = |w: &String| if ["move", "moving"].contains(&w.as_str()) { "reloc".to_string() } else { w.chars().take(5).collect() };
    let small = ["have", "need", "this", "that", "your", "with", "will", "would", "ready", "willing", "country", "work"];
    let shared = k.iter().filter(|w| w.len() > 3 && !small.contains(&w.as_str())).any(|w| a.iter().any(|x| stem(x) == stem(w)));
    !other && personal(asks).is_none_or(|t| personal(key) == Some(t)) && (!yes_no || shared)
}

/// May an answer be saved without the user's own hand? The one about a visa is good for one country only, so
/// it is asked for each form. The user can still save one in the window (D106).
pub fn may_learn(question: &str, key: &str) -> bool {
    may_save(question, key) && personal(question) != Some("permit") && personal(key) != Some("permit")
}

/// Does this question want the password itself? "May I use your saved password?" does not.
pub fn wants_password(question: &str) -> bool {
    has(question, &["password", "passwort", "passphrase", "kennwort"]) && !has(question, &["saved password"])
}

/// Something that is good only once, or that this program never fills in.
fn never(t: &str) -> bool {
    let code = has(t, &["code", "captcha", "one-time", "otp"]) && !has(t, &["postal", "post code", "postcode", "zip", "country code", "country_code", "area code", "dial", "pin code", "pincode"]);
    code || has(t, &["password", "passwort", "passphrase", "card number", "card_number", "credit card", "cvv", "cvc", "iban"])
}

pub fn may_save(question: &str, key: &str) -> bool {
    good_key(key) && ![question, &key.replace('_', " ")].iter().any(|t| declares(t) || never(t))
}

/// The key for a question that wants an ID number. "Do you have a passport?" does not.
pub fn wants_secret(question: &str, key: &str, options: bool) -> Option<String> {
    let first = question.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty()).unwrap_or("").to_lowercase();
    let yes_no = ["do", "does", "did", "have", "has", "is", "are", "can", "could", "will", "would", "may", "should", "hast", "haben", "ist", "sind", "kann", "when", "where", "until", "which", "wann", "wo"].contains(&first.as_str());
    let words = key.replace('_', " ");
    let (q, k) = (crate::browser::id_number(question), crate::browser::id_number(&words));
    if options || yes_no || !(q || k) || ["valid", "expir", "issue", "date", "country", "type"].iter().any(|x| words.contains(x)) {
        return None;
    }
    if k {
        return Some(key.into());
    }
    let names = [("passport", "passport_number"), ("aadha", "aadhaar_number"), ("pan ", "pan_number"), ("social security", "social_security_number"), ("ssn", "social_security_number"), ("driv", "driving_licence_number"), ("tax", "tax_number"), ("steuer", "tax_number")];
    Some(names.iter().find(|(w, _)| has(question, &[w])).map_or("id_number", |x| x.1).into())
}

// ---------- a file with values that the user has already ----------

/// The lines `- Name: value` of a file. Declarations, passwords, file names and notes about a value are left out.
pub fn of_file(text: &str) -> Vec<(String, bool, String)> {
    let mut l: Vec<(String, bool, String)> = Vec::new();
    for line in text.lines() {
        let Some((name, value)) = line.trim().strip_prefix(['-', '*']).and_then(|t| t.split_once(':')) else { continue };
        let (name, value) = (name.trim().trim_matches('*'), value.trim().trim_matches('*').trim());
        let key = slug(name);
        let id = crate::browser::id_number(name);
        let digits = value.chars().filter(char::is_ascii_digit).count();
        let secret = id && digits >= 5 && !value.contains(' ') || id && digits >= 8 && value.split_whitespace().all(|w| w.chars().any(|c| c.is_ascii_digit()));
        let note = id && !secret && !has(value, &["yes", "no,", "ja", "nein"]) && value.to_lowercase() != "no";
        let file = [".pdf", ".docx", ".doc", ".odt"].iter().any(|x| value.to_lowercase().ends_with(x));
        if value.is_empty() || value.chars().count() > MAX_VALUE || note || file || !may_save(name, &key) || l.iter().any(|x| x.0 == key) {
            continue;
        }
        let value = crate::dates::iso(value).unwrap_or_else(|| value.to_string());
        l.push((key, secret, value));
    }
    l
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Arc;

    /// A keyring in memory: tests never touch the one of the user.
    #[derive(Default, Clone)]
    pub struct Memory(pub Arc<Mutex<(Vec<(String, bool, String)>, Option<Trouble>, u32)>>);

    impl Keyring for Memory {
        fn list(&self) -> Result<Vec<Item>, Trouble> {
            let s = guard(&self.0);
            if s.1 == Some(Trouble::Missing) {
                return Err(Trouble::Missing);
            }
            Ok(s.0.iter().map(|(k, sec, v)| Item { key: k.clone(), secret: *sec, locked: s.1.is_some(), stamp: v.len().to_string() }).collect())
        }
        fn read(&self, key: &str, secret: bool) -> Option<String> {
            let mut s = guard(&self.0);
            s.2 += 1;
            s.0.iter().find(|x| x.0 == key && x.1 == secret).map(|x| x.2.clone())
        }
        fn write(&self, key: &str, secret: bool, value: &str) -> Result<(), Trouble> {
            let mut s = guard(&self.0);
            if let Some(t) = s.1 {
                return Err(t);
            }
            s.0.retain(|x| !(x.0 == key && x.1 == secret));
            s.0.push((key.into(), secret, value.into()));
            Ok(())
        }
        fn clear(&self, key: &str, secret: bool) -> Result<(), Trouble> {
            let mut s = guard(&self.0);
            if let Some(t) = s.1 {
                return Err(t);
            }
            s.0.retain(|x| !(x.0 == key && x.1 == secret));
            Ok(())
        }
    }

    pub fn vault(folder: &std::path::Path, l: &[(&str, bool, &str)]) -> (Arc<Vault>, Memory) {
        let m = Memory::default();
        guard(&m.0).0 = l.iter().map(|(k, s, v)| (k.to_string(), *s, v.to_string())).collect();
        let v = Vault::new(Box::new(m.clone()), folder.join("vault-sites"));
        v.refresh();
        (v.into(), m)
    }

    #[test]
    fn values_are_saved_changed_and_removed() {
        let h = crate::tests::home();
        let (v, m) = vault(&h.0, &[]);
        v.set("city", false, " Oslo \n").unwrap();
        v.set("passport_number", true, "X12-345 67").unwrap();
        assert_eq!(v.get("city").unwrap().value, "Oslo");
        assert!(v.get("passport_number").unwrap().secret);
        let reads = guard(&m.0).2;
        v.refresh();
        assert_eq!(guard(&m.0).2, reads, "an entry that did not change is not read again");
        // The other kind: only one of them stays.
        v.set("city", true, "Bergen by").unwrap();
        assert_eq!(guard(&m.0).0.iter().filter(|x| x.0 == "city").count(), 1);
        assert!(v.remove("city").unwrap() && !v.remove("city").unwrap());
        for (k, s, t) in [("City", false, "x"), ("", false, "x"), ("a b", false, "x"), ("a", false, " "), ("a", true, "12-34"), ("a", false, "vault:b")] {
            assert!(v.set(k, s, t).is_err(), "{k}");
        }
        assert!(v.written("passport_number") && !v.written("none"));
    }

    #[test]
    fn a_secret_is_found_however_it_is_written() {
        let h = crate::tests::home();
        let (v, _) = vault(&h.0, &[("passport_number", true, "X12 345-67"), ("city", false, "Oslo"), ("tax_number", true, "9876543210"), ("short", true, "9876543")]);
        for (a, b) in [
            ("No. X1234567.", "No. vault:passport_number."),
            ("x12 345 67 in Oslo", "vault:passport_number in Oslo"),
            ("X-1-2-3-4-5-6-7", "vault:passport_number"),
            ("X12\u{a0}345\u{2013}67", "vault:passport_number"),
            (r#"{"a":"X12\n345\u002d67"}"#, r#"{"a":"vault:passport_number"}"#),
            ("https://a.example/?p=X12%20345%2D67&q=1", "https://a.example/?p=vault:passport_number&q=1"),
            ("X12&nbsp;345&#45;67", "vault:passport_number"),
            ("p=X12%C2%A0345-67", "p=vault:passport_number"),
            ("ü 9876543210 ü 9876543 ü", "ü vault:tax_number ü vault:short ü"),
            ("A X1234567 and X12 345-67", "A vault:passport_number and vault:passport_number"),
            // No secret.
            ("X12345 and 67", "X12345 and 67"),
            ("X12345", "X12345"),
            (r#"["X12345","67"]"#, r#"["X12345","67"]"#),
            ("", ""),
        ] {
            assert_eq!(v.hide(a), b, "{a}");
        }
        let mut o = Outcome { text: Some("X1234567".into()), data: Some(Data::Rows(vec![Ordered(vec![("n".into(), Scalar::Text("tax 98 76 54 32 10".into()))])])), ..crate::actions::blank(true) };
        v.clean(&mut o);
        assert!(o.text.as_deref() == Some("vault:passport_number") && crate::claude::readable(&o).contains("tax vault:tax_number"));
    }

    #[test]
    fn a_key_stands_for_its_value() {
        let h = crate::tests::home();
        let (v, _) = vault(&h.0, &[("first_name", false, "Ann"), ("last_name", false, "Lee"), ("passport_number", true, "X1234567")]);
        assert_eq!(v.put("Oslo"), Ok(Put::Text("Oslo".into())));
        assert_eq!(v.put(" vault:first_name"), Ok(Put::Normal(" Ann".into(), vec!["first_name".into()])));
        assert_eq!(v.put("vault:first_name vault:last_name"), Ok(Put::Normal("Ann Lee".into(), vec!["first_name".into(), "last_name".into()])));
        assert_eq!(v.put("vault:passport_number "), Ok(Put::Secret("passport_number".into())));
        for t in ["No. vault:passport_number", "vault:first_name vault:passport_number", "vault:nothing", "vault:"] {
            let e = v.put(t).unwrap_err();
            assert!(!e.contains("X1234567") && !e.contains("Ann"), "{e}");
        }
        let b = v.block();
        assert!(b.contains("Keys: first_name, last_name\n") && b.ends_with("you): passport_number") && !b.contains("Ann") && !b.contains("X123"), "{b}");
        assert_eq!((v.key_for("lee "), v.key_for("X1234567")), (Some("last_name".into()), None));
    }

    #[test]
    fn a_locked_or_missing_keyring_is_said() {
        let h = crate::tests::home();
        let (v, m) = vault(&h.0, &[("city", false, "Oslo"), ("passport_number", true, "X1234567")]);
        assert!(v.trouble().is_none() && !v.blind());
        guard(&m.0).1 = Some(Trouble::Locked);
        v.refresh();
        assert!(v.trouble() == Some(Trouble::Locked) && !v.blind() && v.all().is_empty());
        assert_eq!(v.hide("X1234567"), "vault:passport_number", "what was known is still found");
        // A service that starts then does not know the secret, so it reads no page.
        let new = Vault::new(Box::new(m.clone()), h.0.join("vault-sites"));
        new.refresh();
        assert!(new.blind() && new.trouble() == Some(Trouble::Locked));
        assert!(v.put("vault:city").unwrap_err().contains("locked") && v.set("a", false, "b").unwrap_err().contains("locked"));
        // No secret among the locked ones: nothing to hide.
        guard(&m.0).0.retain(|x| !x.1);
        new.refresh();
        assert!(!new.blind());
        // Gone, or it tells nothing: the names of the secret keys are kept in a file.
        guard(&m.0).1 = Some(Trouble::Missing);
        new.refresh();
        assert!(new.trouble() == Some(Trouble::Missing) && new.blind());
        assert_eq!(std::fs::read_to_string(h.0.join("vault-secrets")).unwrap(), "passport_number\n");
        // The last secret was removed.
        guard(&m.0).1 = None;
        new.refresh();
        guard(&m.0).1 = Some(Trouble::Missing);
        new.refresh();
        assert!(!new.blind());
    }

    #[test]
    fn a_yes_is_for_one_site_and_one_key() {
        let h = crate::tests::home();
        let (v, m) = vault(&h.0, &[("passport_number", true, "X1234567")]);
        v.allow(&[("a.example".into(), "passport_number".into())]).unwrap();
        let again = Vault::new(Box::new(m), h.0.join("vault-sites"));
        assert!(again.may("a.example", "passport_number") && !again.may("b.a.example", "passport_number") && !again.may("a.example", "tax_number"));
        assert_eq!(again.sites_of("passport_number"), ["a.example"]);
        v.remove("passport_number").unwrap();
        assert!(!again.may("a.example", "passport_number"), "a new value under the key asks again");
    }

    #[test]
    fn what_is_saved_and_what_never() {
        assert_eq!(slug("Notice period (weeks) *"), "notice_period_weeks");
        assert_eq!((slug("vault:city"), slug("1. Straße"), slug("***"), slug("Driver's licence")), ("city".into(), "strasse".into(), String::new(), "drivers_licence".into()));
        for (q, k) in [("Where do you live?", "city"), ("What is your postal code?", "postal_code"), ("Would you move?", "willing_to_relocate"), ("Pin code of your town?", "pin_code")] {
            assert!(may_save(q, k), "{q}");
        }
        for (q, k) in [("Do you confirm that all is true?", "all_true"), ("Do you agree to the terms?", "terms_ok"), ("Which code came by mail?", "mail_code"), ("Your password?", "x"), ("Shall I send it now?", "send"), ("Shall I submit?", "go"), ("x", "")] {
            assert!(!may_save(q, k), "{q}");
        }
        for (q, k, want) in [
            ("What is your passport number?", "", Some("passport_number")),
            ("Passport number?", "passport_no", Some("passport_no")),
            ("Please give your Aadhaar number", "", Some("aadhaar_number")),
            ("Do you have a valid passport?", "valid_passport", None),
            ("When does your passport expire?", "", None),
            ("What is the expiry date of the passport?", "passport_expiry_date", None),
            ("Your city?", "city", None),
        ] {
            assert_eq!(wants_secret(q, k, false).as_deref(), want, "{q}");
        }
    }

    #[test]
    fn a_file_with_values_is_read() {
        let t = "# My values\n\n- First name: Ann\n- **Born**: 7 March 1990\n- Passport number: X12 34 567 8\n- ID numbers (passport): never stored here; I type them, see page 12345\n- Valid passport: yes (until 2031)\n- Resume: ann.pdf\n- Job alerts and marketing mails: no\n- Password: hunter22\nOther: line\n- no colon\n- First name: Twice\n- Empty:\n";
        let l = of_file(t);
        let l: Vec<_> = l.iter().map(|(k, s, v)| (k.as_str(), *s, v.as_str())).collect();
        assert_eq!(l, [("first_name", false, "Ann"), ("born", false, "1990-03-07"), ("passport_number", true, "X12 34 567 8"), ("valid_passport", false, "yes (until 2031)")]);
    }

    /// In a container with a keyring of its own only: it writes.
    #[test]
    fn the_real_keyring() {
        if std::env::var("AGENTOS_TEST_KEYRING").as_deref() != Ok("yes") {
            return;
        }
        let h = crate::tests::home();
        let v = Vault::new(Box::new(Desktop::default()), h.0.join("vault-sites"));
        v.refresh();
        assert!(v.trouble().is_none() && v.all().is_empty());
        v.set("city", false, "Oslo").unwrap();
        v.set("address", false, "Way 1\nOslo ü").unwrap();
        v.set("passport_number", true, "X1234567").unwrap();
        v.set("passport_number", true, "X7654321").unwrap();
        v.set("city", false, "Rome").unwrap();
        let new = Vault::new(Box::new(Desktop::default()), h.0.join("vault-sites"));
        let t = std::time::Instant::now();
        new.refresh();
        println!("read 3 entries in {} ms", t.elapsed().as_millis());
        let l: Vec<_> = new.all().into_iter().map(|e| (e.key, e.secret, e.value)).collect();
        assert_eq!(l, [("address".to_string(), false, "Way 1\nOslo ü".to_string()), ("city".into(), false, "Rome".into()), ("passport_number".into(), true, "X7654321".into())]);
        assert_eq!(new.hide("X76 54321"), "vault:passport_number");
        for n in 0..40 {
            v.set(&format!("k{n}"), false, "x").unwrap();
        }
        let t = std::time::Instant::now();
        new.refresh();
        println!("40 new entries in {} ms", t.elapsed().as_millis());
        let t = std::time::Instant::now();
        new.refresh();
        println!("43 known entries in {} ms", t.elapsed().as_millis());
        assert!(new.remove("city").unwrap() && new.all().len() == 42);
        // Locked: said at once, and nothing hangs.
        let c = zbus::block_on(zbus::Connection::session()).unwrap();
        let p = zbus::ObjectPath::try_from("/org/freedesktop/secrets/collection/login").unwrap();
        zbus::block_on(c.call_method(Some(BUS), "/org/freedesktop/secrets", Some("org.freedesktop.Secret.Service"), "Lock", &(vec![p],))).unwrap();
        let t = std::time::Instant::now();
        new.refresh();
        assert!(new.trouble() == Some(Trouble::Locked) && new.all().is_empty() && !new.blind(), "{:?}", new.trouble());
        // A service that starts now does not know the secret value, but that there is one.
        let late = Vault::new(Box::new(Desktop::default()), h.0.join("vault-sites"));
        late.refresh();
        assert!(late.trouble() == Some(Trouble::Locked) && late.blind());
        assert!(new.set("b", false, "c").unwrap_err().contains("locked"));
        assert!(t.elapsed() < Duration::from_secs(3));
        assert_eq!(new.hide("X7654321"), "vault:passport_number");
    }

    #[test]
    fn a_saved_value_fits_only_its_own_question() {
        for (key, asks, yes_no) in [("city", "City of birth", false), ("notice_period", "How soon can you start?", false), ("expected_salary", "Expected salary per year", false), ("willing_to_relocate", "Are you ready to move to another city?", true), ("willing_to_relocate", "Willing to relocate", true), ("employed_at_present", "Are you employed at present?", true), ("need_visa", "Do you need a visa?", true)] {
            assert!(fits(key, asks, yes_no), "{key} {asks}");
        }
        for (key, asks, yes_no) in [("city", "Do you hold a work permit for this city?", false), ("notice_period", "Salary", false), ("ready_to_travel", "Are you ready to work at night?", true), ("country", "Do you need a visa to work in this country?", false)] {
            assert!(!fits(key, asks, yes_no), "{key} {asks}");
        }
        assert_eq!(["Payment method", "Shipping street", "Visa status", "Mental health", "Current CTC", "Display name"].map(personal), [None, None, Some("permit"), Some("health"), Some("pay"), None]);
        assert_eq!(keys_in("vault:first_name vault:last_name"), ["first_name", "last_name"]);
    }

    #[test]
    fn without_a_keyring_it_says_so() {
        if std::env::var("AGENTOS_TEST_KEYRING").as_deref() != Ok("none") {
            return;
        }
        let h = crate::tests::home();
        let v = Vault::new(Box::new(Desktop::default()), h.0.join("vault-sites"));
        let t = std::time::Instant::now();
        v.refresh();
        assert!(v.trouble() == Some(Trouble::Missing) && !v.blind() && v.set("a", false, "b").is_err());
        assert!(t.elapsed() < Duration::from_secs(20));
    }
}
