//! The HTML of a mail as text. Nothing is loaded. What a reader of the mail would not see is left
//! out, as far as the tags themselves say so; rules in a style sheet are not read.

const VOID: [&str; 14] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
const RAW: [&str; 7] = ["script", "style", "title", "template", "noscript", "iframe", "svg"];
const BLOCK: [&str; 24] = ["p", "div", "br", "hr", "tr", "table", "ul", "ol", "li", "h1", "h2", "h3", "h4", "h5", "h6", "blockquote", "pre", "section", "article", "header", "footer", "dt", "dd", "center"];
const MAX_LINK: usize = 100;

pub fn text(h: &str) -> String {
    let lower = h.to_ascii_lowercase();
    let mut out = Out::default();
    // Name, hidden, and for a link its address and where its text starts.
    let mut open: Vec<(String, bool, Option<(String, usize)>)> = Vec::new();
    let mut i = 0;
    while i < h.len() {
        let hidden = open.last().is_some_and(|o| o.1);
        let next = h[i..].find('<').map_or(h.len(), |n| i + n);
        if next > i {
            if !hidden {
                out.push(&entities(&h[i..next]));
            }
            i = next;
            continue;
        }
        if h[i..].starts_with("<!--") {
            i = h[i..].find("-->").map_or(h.len(), |n| i + n + 3);
            continue;
        }
        let Some((name, close, attrs, end)) = tag(h, i) else {
            if !hidden {
                out.push("<");
            }
            i += 1;
            continue;
        };
        i = end;
        let block = BLOCK.contains(&name.as_str());
        if close {
            if let Some(at) = open.iter().rposition(|o| o.0 == name) {
                if let Some((url, from)) = open[at].2.take().filter(|_| !hidden) {
                    out.link(&url, from);
                }
                open.truncate(at);
            }
        } else if RAW.contains(&name.as_str()) {
            i = lower[i..].find(&format!("</{name}")).map_or(h.len(), |n| i + n);
            i = h[i..].find('>').map_or(h.len(), |n| i + n + 1);
            continue;
        } else {
            // Tags that end where the next one starts.
            let same: &[&str] = match name.as_str() {
                "td" | "th" => &["td", "th", "p"],
                "tr" => &["td", "th", "tr", "p"],
                "li" => &["li", "p"],
                "dt" | "dd" => &["dt", "dd", "p"],
                _ if block => &["p"],
                _ => &[],
            };
            while open.last().is_some_and(|o| same.contains(&o.0.as_str())) {
                open.pop();
            }
            let hidden = open.last().is_some_and(|o| o.1) || name == "head" || unseen(&attrs);
            let get = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim());
            if !hidden && name == "img" && let Some(a) = get("alt").filter(|a| !a.is_empty()) {
                out.push(&format!("[picture: {a}]"));
            }
            // Deeper is no real mail, and would only take time.
            if !VOID.contains(&name.as_str()) && open.len() < 1000 {
                let link = get("href").filter(|u| name == "a" && !hidden && (u.starts_with("http://") || u.starts_with("https://"))).map(|u| (u.to_string(), out.0.len()));
                open.push((name.clone(), hidden, link));
            }
        }
        if block && !open.last().is_some_and(|o| o.1) {
            out.line();
        } else if name == "td" || name == "th" {
            out.push(" ");
        }
    }
    out.0.trim().to_string()
}

#[derive(Default)]
struct Out(String);

impl Out {
    /// White space counts once.
    fn push(&mut self, t: &str) {
        for c in t.chars() {
            if c.is_whitespace() || c == '\u{a0}' {
                if !self.0.is_empty() && !self.0.ends_with([' ', '\n']) {
                    self.0.push(' ');
                }
            } else if !c.is_control() && !matches!(c, '\u{ad}' | '\u{34f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{feff}') {
                self.0.push(c);
            }
        }
    }

    fn line(&mut self) {
        while self.0.ends_with(' ') {
            self.0.pop();
        }
        if !self.0.is_empty() && !self.0.ends_with('\n') {
            self.0.push('\n');
        }
    }

    /// Where a link leads, when its text does not say it.
    fn link(&mut self, url: &str, from: usize) {
        let said = self.0.get(from..).unwrap_or("").trim().to_string();
        if said.is_empty() || said == url || said == url.trim_end_matches('/') {
            return;
        }
        let shown = if url.chars().count() <= MAX_LINK { url.to_string() } else { format!("a long address on {}", url.split(['/', '?', '#']).nth(2).unwrap_or("?")) };
        while self.0.ends_with([' ', '\n']) {
            self.0.pop();
        }
        self.0 += &format!(" ({shown})");
    }
}

type Attrs = Vec<(String, String)>;

/// Name, closing or not, attributes, and where it ends.
fn tag(h: &str, at: usize) -> Option<(String, bool, Attrs, usize)> {
    let b = h.as_bytes();
    let mut i = at + 1;
    let close = b.get(i) == Some(&b'/');
    i += close as usize;
    if !b.get(i).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'!' || *c == b'?') {
        return None;
    }
    let ends = |c: u8| c.is_ascii_whitespace() || c == b'>' || c == b'/';
    let from = i;
    while i < b.len() && !ends(b[i]) {
        i += 1;
    }
    let name = h[from..i].to_ascii_lowercase();
    let mut attrs = Vec::new();
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        if i >= b.len() || b[i] == b'>' {
            return Some((name, close, attrs, (i + 1).min(b.len())));
        }
        let from = i;
        i += 1;
        while i < b.len() && !ends(b[i]) && b[i] != b'=' {
            i += 1;
        }
        let key = h[from..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if b.get(i) == Some(&b'=') {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let quote = b.get(i).copied().filter(|q| *q == b'"' || *q == b'\'');
            i += quote.is_some() as usize;
            let from = i;
            while i < b.len() && quote.map_or(!b[i].is_ascii_whitespace() && b[i] != b'>', |q| b[i] != q) {
                i += 1;
            }
            value = entities(&h[from..i]);
            i = (i + quote.is_some() as usize).min(b.len());
        }
        attrs.push((key, value));
    }
}

fn unseen(attrs: &Attrs) -> bool {
    attrs.iter().any(|(k, v)| match k.as_str() {
        "hidden" => true,
        "style" => {
            let v: String = v.to_ascii_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
            let zero = |w: &str| v.split(';').any(|p| p.strip_prefix(w).is_some_and(|r| r.trim_end_matches("!important").trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%').parse::<f32>().is_ok_and(|n| n < 0.1)));
            ["display:none", "visibility:hidden", "mso-hide:all"].iter().any(|w| v.contains(w)) || ["font-size:", "opacity:", "max-height:"].iter().any(|w| zero(w))
        }
        _ => false,
    })
}

const NAMED: [(&str, &str); 39] = [
    ("amp", "&"), ("lt", "<"), ("gt", ">"), ("quot", "\""), ("apos", "'"), ("nbsp", " "), ("copy", "©"), ("reg", "®"), ("trade", "™"), ("euro", "€"), ("pound", "£"), ("yen", "¥"), ("cent", "¢"),
    ("ndash", "–"), ("mdash", "—"), ("hellip", "…"), ("lsquo", "‘"), ("rsquo", "’"), ("ldquo", "“"), ("rdquo", "”"), ("laquo", "«"), ("raquo", "»"), ("bull", "•"), ("middot", "·"), ("deg", "°"), ("times", "×"),
    ("auml", "ä"), ("ouml", "ö"), ("uuml", "ü"), ("Auml", "Ä"), ("Ouml", "Ö"), ("Uuml", "Ü"), ("szlig", "ß"), ("eacute", "é"), ("egrave", "è"), ("agrave", "à"), ("ccedil", "ç"), ("shy", ""), ("zwnj", ""),
];

fn entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out += &rest[..i];
        rest = &rest[i + 1..];
        let end = rest.bytes().take(10).position(|b| b == b';');
        let known = end.and_then(|e| {
            let w = &rest[..e];
            let c = match w.strip_prefix('#') {
                Some(n) => char::from_u32(n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?)?.to_string(),
                None => NAMED.iter().find(|(k, _)| *k == w)?.1.to_string(),
            };
            Some((c, e))
        });
        match known {
            Some((c, e)) => {
                out += &c;
                rest = &rest[e + 1..];
            }
            None => out.push('&'),
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::text;

    #[test]
    fn mail_html_as_text() {
        let h = "<html><head><title>T</title><style>p{x:y}</style></head><body><h1>Gr&uuml;&#223;e</h1><p>One\n two&nbsp;<b>bold</b><br>next<p style='display: none'>HIDDEN<p>seen</p><div style=\"font-size:0px\">H2 <b>H3</b></div><div style='font-size:0.9em'>small</div><span hidden>H4</span>
<table><tr><td>A<td>1<tr><td>B</td><td>2</td></tr></table><script>if (a<b) alert('</p>')</script><a href='https://x.example/a?b=1&amp;c=2'>click</a> <a href=\"http://y.example\">http://y.example</a><img src=x alt='A cat'><!-- no --> 1 < 2 &unknown; &";
        assert_eq!(text(h), "Grüße\nOne two bold\nnext\nseen\nsmall\nA 1\nB 2\nclick (https://x.example/a?b=1&c=2) http://y.example[picture: A cat] 1 < 2 &unknown; &");
    }

    #[test]
    fn broken_html_does_not_hang_or_panic() {
        for h in ["<", "<a", "<a href", "<a href=", "<a href='x", "</", "</p", "<!--", "<script>", "ü<ü>ä</ü>", "<p style='é", "&#xffffffff;&#0;&;", "<a href='https://é/'>é</a", "<İ><script></SCRIPT"] {
            text(h);
        }
        let long = "<div>".repeat(200_000) + "x";
        assert_eq!(text(&long), "x");
        assert_eq!(text(&format!("<a href='https://t.example/{}'>go</a>", "x".repeat(200))), "go (a long address on t.example)");
    }
}
