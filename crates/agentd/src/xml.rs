//! Office files as they are on the disk, for changing one small piece of them (D74): a strict reader
//! for XML that knows the place of every element, and one for the list of a zip file. All other
//! bytes stay as they are.

use std::ops::Range;

use crate::shape;

type R<T> = Result<T, String>;

pub struct El {
    /// `<`, the first byte after the opening tag, `<` of the closing tag, the first byte after it.
    pub start: usize,
    pub open: usize,
    pub close: usize,
    pub end: usize,
    name: usize,
    /// The first element after this one and all inside it.
    next: usize,
    pub up: usize,
}

pub struct Tree<'a> {
    pub s: &'a str,
    pub els: Vec<El>,
}

const ODD: &str = "its XML is not as office programs write it";

impl<'a> Tree<'a> {
    pub fn new(s: &'a str) -> R<Tree<'a>> {
        // Office programs never write these; they are used to fill the memory or to name other files.
        if s.contains("<!DOCTYPE") || s.contains("<!ENTITY") {
            return Err("its XML has definitions of its own, which is not safe".into());
        }
        let b = s.as_bytes();
        let (mut els, mut open, mut i) = (Vec::<El>::new(), Vec::<usize>::new(), 0);
        while let Some(at) = s[i..].find('<').map(|n| n + i) {
            let rest = &s[at..];
            let skip = |end: &str| rest.find(end).map(|n| at + n + end.len()).ok_or(ODD);
            if rest.starts_with("<!--") {
                i = skip("-->")?;
            } else if rest.starts_with("<![CDATA[") {
                i = skip("]]>")?;
            } else if rest.starts_with("<?") {
                i = skip("?>")?;
            } else if rest.starts_with("</") {
                let e = skip(">")?;
                let j = open.pop().ok_or(ODD)?;
                let next = els.len();
                let el = &mut els[j];
                if s[at + 2..e - 1].trim_end() != &s[el.start + 1..el.name] {
                    return Err(ODD.into());
                }
                (el.close, el.end, el.next) = (at, e, next);
                i = e;
            } else {
                let e = at + shape::tag_end(rest).ok_or(ODD)? + 1;
                let closed = b[e - 2] == b'/';
                let name = at + 1 + s[at + 1..e].find(|c: char| c.is_whitespace() || c == '/' || c == '>').ok_or(ODD)?;
                if name == at + 1 || (els.is_empty() != open.is_empty()) {
                    return Err(ODD.into());
                }
                let n = els.len();
                els.push(El { start: at, open: e, close: e, end: e, name, next: n + 1, up: open.last().copied().unwrap_or(0) });
                if !closed {
                    open.push(n);
                }
                i = e;
            }
        }
        if els.is_empty() || !open.is_empty() {
            return Err(ODD.into());
        }
        Ok(Tree { s, els })
    }

    pub fn name(&self, i: usize) -> &'a str {
        &self.s[self.els[i].start + 1..self.els[i].name]
    }
    /// The opening tag.
    pub fn tag(&self, i: usize) -> &'a str {
        &self.s[self.els[i].start..self.els[i].open]
    }
    pub fn attr(&self, i: usize, k: &str) -> Option<String> {
        shape::attr(&self.s[self.els[i].name..self.els[i].open], k)
    }
    /// All of it, with its tags.
    pub fn text(&self, i: usize) -> &'a str {
        &self.s[self.els[i].start..self.els[i].end]
    }
    pub fn inner(&self, i: usize) -> &'a str {
        &self.s[self.els[i].open..self.els[i].close]
    }
    pub fn kids(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let end = self.els[i].next;
        let first = (i + 1 < end).then_some(i + 1);
        std::iter::successors(first, move |j| Some(self.els[*j].next).filter(|n| *n < end))
    }
    pub fn kid(&self, i: usize, name: &str) -> Option<usize> {
        self.kids(i).find(|k| self.name(*k) == name)
    }
    /// Everything inside.
    pub fn all(&self, i: usize) -> Range<usize> {
        i + 1..self.els[i].next
    }
    pub fn first(&self, name: &str) -> Option<usize> {
        (0..self.els.len()).find(|i| self.name(*i) == name)
    }
    pub fn is_empty_tag(&self, i: usize) -> bool {
        self.els[i].open == self.els[i].end
    }
    /// This element and those around it, from the inside out.
    pub fn around(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(i), |j| (*j != 0).then(|| self.els[*j].up))
    }
}

/// The characters of a piece of text and the place of each; `None` when there is more than text.
pub fn chars(s: &str, at: Range<usize>) -> Option<Vec<(char, Range<usize>)>> {
    let mut out = Vec::new();
    let mut i = at.start;
    while i < at.end {
        let c = s[i..].chars().next()?;
        let mut n = c.len_utf8();
        let mut c = c;
        if c == '<' {
            return None;
        }
        if c == '&' {
            n = s[i..at.end].find(';')? + 1;
            let t = shape::entities(&s[i..i + n]);
            c = t.chars().next().filter(|_| t.chars().count() == 1)?;
        }
        out.push((c, i..i + n));
        i += n;
    }
    Some(out)
}

pub fn esc(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Characters that XML cannot hold.
pub fn unfit(t: &str) -> bool {
    t.chars().any(|c| (c.is_control() && !matches!(c, '\n' | '\t' | '\r')) || matches!(c, '\u{fffe}' | '\u{ffff}'))
}

/// An opening tag with one attribute set or, with `None`, taken out.
pub fn with_attr(tag: &str, name: &str, value: Option<&str>) -> String {
    let mut out = tag.to_string();
    let mut from = 0;
    while let Some(i) = out[from..].find(name).map(|n| n + from) {
        let rest = &out[i + name.len()..];
        let eq = rest.len() - rest.trim_start().len();
        if out[..i].ends_with(char::is_whitespace) && rest[eq..].starts_with('=') {
            let v = &rest[eq + 1..];
            let lead = v.len() - v.trim_start().len();
            let q = v[lead..].chars().next().unwrap_or('"');
            if let Some(e) = v[lead + 1..].find(q) {
                let end = i + name.len() + eq + 1 + lead + 1 + e + 1;
                let start = out[..i].trim_end().len();
                out.replace_range(start..end, &value.map(|v| format!(" {name}=\"{}\"", esc(v))).unwrap_or_default());
                return out;
            }
        }
        from = i + name.len();
    }
    if let Some(v) = value {
        let at = if out.ends_with("/>") { out.len() - 2 } else { out.len() - 1 };
        out.insert_str(at, &format!(" {name}=\"{}\"", esc(v)));
    }
    out
}

/// One place in a text, and what stands there afterwards.
#[derive(Debug, Clone)]
pub struct Edit {
    pub at: Range<usize>,
    pub new: String,
}

pub fn put(at: usize, new: impl Into<String>) -> Edit {
    Edit { at: at..at, new: new.into() }
}
pub fn swap(at: Range<usize>, new: impl Into<String>) -> Edit {
    Edit { at, new: new.into() }
}

/// Makes the edits; what stands at the same place keeps its order.
pub fn apply(s: &str, mut edits: Vec<Edit>) -> R<String> {
    edits.sort_by_key(|e| (e.at.start, e.at.end));
    let mut out = String::with_capacity(s.len() + 200);
    let mut from = 0;
    for e in edits {
        if e.at.start < from || !s.is_char_boundary(e.at.start) || !s.is_char_boundary(e.at.end) {
            return Err("two changes at the same place".into());
        }
        out += &s[from..e.at.start];
        out += &e.new;
        from = e.at.end;
    }
    Ok(out + &s[from..])
}

// ---------- zip ----------

pub struct Entry {
    pub name: String,
    pub crc: u32,
    pub size: u64,
    pub method: u16,
    flags: u16,
    data: Range<usize>,
}

const MAX_ALL: u64 = 200_000_000;

/// What a zip file holds, from its own list. Nothing is unpacked.
pub fn zip_list(b: &[u8]) -> R<Vec<Entry>> {
    let bad = || "the file is damaged, or not what its name says".to_string();
    let n2 = |i: usize| b.get(i..i + 2).map(|x| u16::from_le_bytes([x[0], x[1]])).ok_or_else(bad);
    let n4 = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]])).ok_or_else(bad);
    if b.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
        return Err("it is protected by a password, or in an old format".into());
    }
    let last = b.len().checked_sub(22).ok_or_else(bad)?;
    let end = (last.saturating_sub(65_536)..=last).rev().find(|i| b[*i..].starts_with(b"PK\x05\x06")).ok_or_else(bad)?;
    let (count, mut at) = (n2(end + 10)? as usize, n4(end + 16)? as usize);
    if count == 0xffff || at == 0xffff_ffff {
        return Err("it is too large".into());
    }
    let (mut out, mut all) = (Vec::<Entry>::with_capacity(count), 0u64);
    let mut names = std::collections::HashSet::new();
    for _ in 0..count {
        if n4(at)? != 0x0201_4b50 {
            return Err(bad());
        }
        let (flags, method, crc, packed, size) = (n2(at + 8)?, n2(at + 10)?, n4(at + 16)?, n4(at + 20)? as usize, n4(at + 24)? as u64);
        let (name, extra, note, place) = (n2(at + 28)? as usize, n2(at + 30)? as usize, n2(at + 32)? as usize, n4(at + 42)? as usize);
        let name = String::from_utf8(b.get(at + 46..at + 46 + name).ok_or_else(bad)?.to_vec()).map_err(|_| bad())?;
        at += 46 + name.len() + extra + note;
        if n4(place)? != 0x0403_4b50 {
            return Err(bad());
        }
        let from = place + 30 + n2(place + 26)? as usize + n2(place + 28)? as usize;
        let data = from..from.checked_add(packed).filter(|e| *e <= b.len()).ok_or_else(bad)?;
        if flags & 1 != 0 {
            return Err("it is protected by a password".into());
        }
        if name.starts_with('/') || name.contains('\\') || name.split('/').any(|p| p == "..") || name.chars().any(char::is_control) || !names.insert(name.to_lowercase()) {
            return Err("it holds wrong or double names inside".into());
        }
        all += size;
        if all > MAX_ALL {
            return Err("it is too large when unpacked".into());
        }
        out.push(Entry { name, crc, size, method, flags, data });
    }
    Ok(out)
}

/// Are all parts of `old` in `new` byte for byte, except those in `changed` and `gone`, in the same
/// order, and nothing new but `changed`?
pub fn same_parts(old: &[u8], new: &[u8], changed: &[&str], gone: &[&str]) -> R<()> {
    let (a, b) = (zip_list(old)?, zip_list(new)?);
    let stay: Vec<&Entry> = a.iter().filter(|e| !gone.contains(&e.name.as_str())).collect();
    let more = &b[stay.len().min(b.len())..];
    let ok = b.len() >= stay.len()
        && more.iter().all(|e| changed.contains(&e.name.as_str()))
        && stay.iter().zip(&b).all(|(x, y)| x.name == y.name && (changed.contains(&x.name.as_str()) || (x.crc == y.crc && x.size == y.size && x.method == y.method && x.flags & !8 == y.flags & !8 && old[x.data.clone()] == new[y.data.clone()])));
    ok.then_some(()).ok_or_else(|| "other parts of the file would change too".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_and_edits() {
        let s = "<?xml version=\"1.0\"?><a x='1'><b/>t&amp;u<c k=\"a>b\">z</c></a>";
        let t = Tree::new(s).unwrap();
        assert_eq!((t.name(0), t.attr(0, "x").unwrap().as_str(), t.kids(0).map(|k| t.name(k)).collect::<Vec<_>>()), ("a", "1", vec!["b", "c"]));
        assert_eq!((t.inner(2), t.attr(2, "k").unwrap().as_str(), t.els[2].up), ("z", "a>b", 0));
        let c = chars(s, t.els[1].end..t.els[2].start).unwrap();
        assert_eq!(c.iter().map(|c| c.0).collect::<String>(), "t&u");
        assert_eq!(apply(s, vec![swap(c[1].1.clone(), "+"), put(t.els[1].end, "1"), put(t.els[1].end, "2")]).unwrap(), "<?xml version=\"1.0\"?><a x='1'><b/>12t+u<c k=\"a>b\">z</c></a>");
        for bad in ["", "<a>", "<a></b>", "</a>", "<a/><b/>", "<!DOCTYPE a><a/>", "<a", "<a><b></a></b>"] {
            assert!(Tree::new(bad).is_err(), "{bad}");
        }
        assert_eq!(with_attr("<a xb=\"1\" b='2' c=\"3\"/>", "b", Some("9")), "<a xb=\"1\" b=\"9\" c=\"3\"/>");
        assert_eq!(with_attr("<a b='2' c=\"3\">", "b", None), "<a c=\"3\">");
        assert_eq!(with_attr("<a/>", "b", Some("<")), "<a b=\"&lt;\"/>");
    }

    #[test]
    fn broken_zips_are_refused() {
        for b in [&b""[..], b"PK\x05\x06", &[0; 40], b"PK\x05\x06\0\0\0\0\xff\0\xff\0\0\0\0\0\x20\0\0\0\0\0"] {
            assert!(zip_list(b).is_err());
        }
    }
}
