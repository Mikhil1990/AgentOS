//! The pictures of the window (D110). They are written here as SVG, so there is no image file to load, they are
//! sharp at every size, and they can show what is true now: the hour, the model, the areas that are switched on.
//! Nothing moves by itself: drawing costs processor time.

use std::fmt::Write;

use cosmic::iced::{Color, Length};
use cosmic::prelude::*;
use cosmic::widget::{self, svg};

use crate::Message;

/// The two colours and the sign of an area. The names are those of the service and those of a workflow.
fn area(a: &str) -> ([&'static str; 2], &'static str) {
    match a {
        "files" => (["#f2ab3c", "#d8662a"], r#"<path d="M4 8.5a2 2 0 0 1 2-2h3.6l2 2.2H18a2 2 0 0 1 2 2V16a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z"/><path d="M4 11.8h16"/>"#),
        "documents" | "docs" => (["#5b9bf8", "#2c5fd3"], r#"<path d="M7 4.5h6.5L18 9v9a1.8 1.8 0 0 1-1.8 1.8H7.8A1.8 1.8 0 0 1 6 18V6.300a1.800 1.800 0 0 1 1-1.700z"/><path d="M13.400 4.800V9H17.600M9 12.800h6M9 16h4"/>"#),
        "sheets" => (["#48c487", "#15835a"], r#"<rect x="4.500" y="5.500" width="15" height="13" rx="2"/><path d="M4.500 10h15M4.500 14.300h15M10 5.500v13"/>"#),
        "web" => (["#2cbccb", "#0d7590"], r#"<circle cx="12" cy="12" r="7.500"/><path d="M4.500 12h15M12 4.500c2.600 2.200 3.500 4.800 3.500 7.500s-.9 5.300-3.500 7.500c-2.600-2.200-3.500-4.800-3.500-7.500s.9-5.300 3.500-7.500z"/>"#),
        "email" => (["#f77f72", "#c83d61"], r#"<rect x="4" y="6.300" width="16" height="11.700" rx="2"/><path d="M4.600 7.600 12 13l7.400-5.400"/>"#),
        "calendar" => (["#a68af5", "#6545c9"], r#"<rect x="4.500" y="6" width="15" height="13" rx="2"/><path d="M4.500 10.300h15M8.600 4.200v3.400M15.400 4.200v3.400M8.500 14.500h2.500"/>"#),
        "ask" => (["#f0b94a", "#c27a12"], r#"<path d="M6 5h12a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-6l-4 3.500V16H6a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z"/><path d="M10.300 8.800a1.800 1.800 0 1 1 2.600 1.600c-.6.3-.9.7-.9 1.300M12 13.700v.1"/>"#),
        "reply" => (["#5cc48a", "#1c7f58"], r#"<path d="M6.500 19.500v-15M6.500 5.200h11.200l-2.300 3.700 2.300 3.700H6.500"/>"#),
        "start" => (["#7b8cf7", "#4450cf"], r#"<path d="M9 6.500v11l8.500-5.500z"/>"#),
        "vault" => (["#4fb7a4", "#1b6f73"], r#"<rect x="5.800" y="10.800" width="12.400" height="8.400" rx="2"/><path d="M8.500 10.800V8.400a3.500 3.500 0 0 1 7 0v2.400M12 14.200v1.800"/>"#),
        "workflows" => (["#7b8cf7", "#4450cf"], r#"<circle cx="7" cy="6.800" r="2.300"/><circle cx="17" cy="12" r="2.300"/><circle cx="7" cy="17.200" r="2.300"/><path d="M9.200 7.900l5.600 3M9.200 16.100l5.600-3"/>"#),
        "changes" => (["#f2ab3c", "#d8662a"], r#"<path d="M5 12a7 7 0 1 0 2.300-5.200L5 9M5 5v4h4M12 8.300V12l2.700 1.800"/>"#),
        "settings" => (["#8a9aa5", "#4e5f6b"], r#"<path d="M4.500 8.500h7.500M16.500 8.500h3M4.500 15.500h3M12 15.500h7.500"/><circle cx="14.200" cy="8.500" r="2.200"/><circle cx="9.800" cy="15.500" r="2.200"/>"#),
        "claude_logs" => (["#e09a70", "#ad5733"], r#"<path d="M6 5.500h12a2 2 0 0 1 2 2v6.500a2 2 0 0 1-2 2h-6.500L7.500 19.300V16H6a2 2 0 0 1-2-2V7.500a2 2 0 0 1 2-2z"/><path d="M8.300 9.200h7.400M8.300 12.300h4.700"/>"#),
        _ => (["#8595a8", "#4c5c70"], r#"<path d="M12 4.500 13.900 10.100 19.500 12 13.900 13.900 12 19.500 10.100 13.900 4.500 12 10.100 10.100z"/>"#),
    }
}

fn picture<'a>(t: String, w: impl Into<Length>, h: impl Into<Length>) -> widget::Svg<'a, cosmic::Theme> {
    svg(svg::Handle::from_memory(t.into_bytes())).width(w).height(h)
}

/// The sign of an area on its colours. It only repeats what words beside it say.
pub fn tile<'a>(name: &str, size: f32) -> Element<'a, Message> {
    let (colors, sign) = area(name);
    draw(colors, sign, size)
}

/// The sign of what a step does, on the colours of the area where it does it.
pub fn step<'a>(action: &str, size: f32) -> Element<'a, Message> {
    let (at, verb) = action.split_once('.').unwrap_or((action, ""));
    let (colors, own) = area(match at {
        "tabs" | "page" => "web",
        a => a,
    });
    let sign = match verb {
        "find" => r#"<circle cx="11" cy="11" r="5.200"/><path d="M15 15l4 4"/>"#,
        "get" | "read" => r#"<path d="M3.800 12S6.800 6.600 12 6.600 20.200 12 20.200 12 17.200 17.400 12 17.400 3.800 12 3.800 12z"/><circle cx="12" cy="12" r="2.500"/>"#,
        "click" => r#"<path d="M6.500 5.500 18 10.300l-4.900 1.900-1.900 4.900z"/><path d="M14.300 13.500 18.500 17.700"/>"#,
        "type" | "fill" | "edit" | "write" | "set" => r#"<path d="M5.200 18.800l.9-3.900 9.200-9.200a1.900 1.900 0 0 1 2.700 0l.3.3a1.900 1.900 0 0 1 0 2.700l-9.200 9.200z"/><path d="M13.700 7.300l3 3"/>"#,
        "create" => r#"<path d="M12 6v12M6 12h12"/>"#,
        "send" => r#"<path d="M19.500 4.500 4.500 10.500l6 3 3 6z"/><path d="M19.500 4.500l-9 9"/>"#,
        "move" | "copy" | "export" => r#"<path d="M5 9h13.500l-3-3M19 15H5.500l3 3"/>"#,
        _ => own,
    };
    draw(colors, sign, size)
}

fn draw<'a>([a, b]: [&str; 2], sign: &str, size: f32) -> Element<'a, Message> {
    let t = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient><linearGradient id="h" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".28"/><stop offset=".55" stop-color="#fff" stop-opacity="0"/></linearGradient></defs><rect width="40" height="40" rx="11" fill="url(#g)"/><rect width="40" height="40" rx="11" fill="url(#h)"/><g transform="translate(8 8)" fill="none" stroke="#fff" stroke-width="1.700" stroke-linecap="round" stroke-linejoin="round">{sign}</g></svg>"##
    );
    picture(t, size, size).into()
}

/// A small window in a look: "light", "dark", or half of each.
pub fn look<'a>(name: &str) -> Element<'a, Message> {
    let half = |back: &str, side: &str, card: &str, line: &str, clip: &str| format!(r##"<g clip-path="url(#{clip})"><rect width="150" height="84" fill="{back}"/><rect x="6" y="6" width="34" height="72" rx="5" fill="{side}"/><path d="M12 16h20M12 25h15M12 34h18" stroke="{line}" stroke-width="3" stroke-linecap="round"/><rect x="48" y="6" width="96" height="32" rx="6" fill="url(#s)"/><rect x="54" y="25" width="60" height="8" rx="4" fill="{card}"/><rect x="48" y="45" width="45" height="33" rx="5" fill="{card}"/><rect x="99" y="45" width="45" height="33" rx="5" fill="{card}"/><path d="M54 68h24M105 68h28" stroke="{line}" stroke-width="3" stroke-linecap="round"/><rect x="54" y="51" width="10" height="10" rx="3" fill="#2cbccb"/><rect x="105" y="51" width="10" height="10" rx="3" fill="#f2ab3c"/></g>"##);
    let (light, dark) = (|c: &str| half("#eef0f0", "#ffffff", "#ffffff", "#c3cacb", c), |c: &str| half("#16191a", "#24292a", "#2b3132", "#5b6567", c));
    let body = match name {
        "light" => light("all"),
        "dark" => dark("all"),
        _ => light("all") + &dark("half"),
    };
    picture(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 150 84"><defs><linearGradient id="s"><stop offset="0" stop-color="#07364d"/><stop offset="1" stop-color="#5cc0a6"/></linearGradient><clipPath id="all"><rect width="150" height="84" rx="8"/></clipPath><clipPath id="half"><path d="M92 0h50a8 8 0 0 1 8 8v68a8 8 0 0 1-8 8H58z"/></clipPath></defs>{body}</svg>"##), 150.0, 84.0).into()
}

fn hex(c: Color) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
}

/// A share as a ring: `share` from 0 to 1. The number stands in it.
pub fn ring<'a>(share: f32, color: Color, ground: Color, size: f32) -> Element<'a, Message> {
    let round = 2.0 * std::f32::consts::PI * 18.0;
    let on = round * share.clamp(0.0, 1.0);
    let arc = if on > 0.0 { format!(r#"<circle cx="22" cy="22" r="18" stroke="{}" stroke-dasharray="{on:.1} {round:.1}" stroke-linecap="{}" transform="rotate(-90 22 22)"/>"#, hex(color), if share < 1.0 { "round" } else { "butt" }) } else { String::new() };
    let t = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 44 44" fill="none" stroke-width="4"><circle cx="22" cy="22" r="18" stroke="{}" stroke-opacity="{:.2}"/>{arc}</svg>"#, hex(ground), ground.a);
    picture(t, size, size).into()
}

/// The part of the day, by the hour of the clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Day {
    Morning,
    Noon,
    Evening,
    Night,
}

impl Day {
    pub fn at(hour: i32) -> Day {
        match hour {
            5..11 => Day::Morning,
            11..17 => Day::Noon,
            17..22 => Day::Evening,
            _ => Day::Night,
        }
    }

    pub fn greeting(self) -> &'static str {
        match self {
            Day::Morning => "Good morning",
            Day::Noon => "Good afternoon",
            Day::Evening => "Good evening",
            Day::Night => "Still awake",
        }
    }

    /// The sky from left to right. White text stands on the left, so it is dark there at each hour.
    pub fn sky(self) -> [Color; 4] {
        let c = |v: u32| Color::from_rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8);
        match self {
            Day::Morning => [0x0f2f4d, 0x3c4a78, 0xb0607c, 0xf0a273],
            Day::Noon => [0x07364d, 0x0b566c, 0x14808a, 0x5cc0a6],
            Day::Evening => [0x1a1c47, 0x432a69, 0x9a3f74, 0xea7f5e],
            Day::Night => [0x090e22, 0x121f45, 0x1d3f6b, 0x2b7480],
        }
        .map(c)
    }
}

/// How the model is: this is what the eyes show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mood {
    Asleep,
    Waking,
    Awake,
    Busy,
    Unwell,
}

/// The assistant with the areas that are switched on around it.
pub fn scene<'a>(areas: &[String], mood: Mood, day: Day, narrow: bool) -> Element<'a, Message> {
    // A flat ellipse, turned a little: the orbits.
    const ORBITS: [(f32, f32); 3] = [(92.0, 46.0), (142.0, 78.0), (196.0, 116.0)];
    const TILT: f32 = -0.30;
    let (cx, cy) = (268.0_f32, 128.0_f32);
    let at = |orbit: usize, angle: f32| {
        let (rx, ry) = ORBITS[orbit];
        let (x, y) = (rx * angle.cos(), ry * angle.sin());
        (cx + x * TILT.cos() - y * TILT.sin(), cy + x * TILT.sin() + y * TILT.cos())
    };
    let mut t = String::from(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 460 270"><defs>
<radialGradient id="glow"><stop offset="0" stop-color="#fff" stop-opacity=".42"/><stop offset=".45" stop-color="#fff" stop-opacity=".12"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient>
<radialGradient id="ball" cx=".36" cy=".28" r=".85"><stop offset="0" stop-color="#ffffff"/><stop offset=".5" stop-color="#d9f1f3"/><stop offset="1" stop-color="#7fb9c9"/></radialGradient>
<linearGradient id="line" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#fff" stop-opacity=".04"/><stop offset=".5" stop-color="#fff" stop-opacity=".5"/><stop offset="1" stop-color="#fff" stop-opacity=".12"/></linearGradient>"##);
    // Orbit and angle: none covers another one or the words, and none is under the request box.
    let places: [(usize, f32); 6] = [(1, 4.1), (2, 4.65), (1, 5.35), (2, 5.95), (0, 2.7), (2, 0.78)];
    let shown: Vec<&String> = areas.iter().take(if narrow { 0 } else { places.len() }).take(places.len()).collect();
    for (i, a) in shown.iter().enumerate() {
        let [from, to] = area(a).0;
        let _ = write!(t, r#"<linearGradient id="p{i}" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{from}"/><stop offset="1" stop-color="{to}"/></linearGradient>"#);
    }
    t += "</defs>";
    // Stars: many at night, a few at dusk, none by day.
    let stars = match day {
        Day::Night => 34,
        Day::Evening => 16,
        Day::Morning => 6,
        Day::Noon => 0,
    };
    let mut seed = 11_u32;
    let mut next = |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % n
    };
    for _ in 0..stars {
        let (x, y, r, a) = (10 + next(440), 8 + next(240), 5 + next(9), 30 + next(60));
        let _ = write!(t, r##"<circle cx="{x}" cy="{y}" r="{:.1}" fill="#fff" opacity=".{a}"/>"##, r as f32 / 10.0);
    }
    let glow = if mood == Mood::Asleep || mood == Mood::Unwell { ".5" } else { "1" };
    let _ = write!(t, r##"<circle cx="{cx}" cy="{cy}" r="126" fill="url(#glow)" opacity="{glow}"/>"##);
    for (rx, ry) in ORBITS {
        let _ = write!(t, r##"<ellipse cx="{cx}" cy="{cy}" rx="{rx}" ry="{ry}" fill="none" stroke="url(#line)" stroke-width="1.200" transform="rotate({:.1} {cx} {cy})"/>"##, TILT.to_degrees());
    }
    if narrow {
        // There is no room beside the words.
        t += "</svg>";
        return picture(t, 300.0, 176.0).into();
    }
    // The face. A picture of what the line beside it says in words.
    let ink = "#123c4d";
    let eyes = match mood {
        Mood::Asleep => format!(r##"<path d="M-18 2q6 6 12 0M6 2q6 6 12 0" stroke="{ink}" stroke-width="3.200" fill="none" stroke-linecap="round"/>"##),
        Mood::Waking => format!(r##"<path d="M-17 1h10M7 1h10" stroke="{ink}" stroke-width="5" stroke-linecap="round"/>"##),
        Mood::Awake => format!(r##"<rect x="-16" y="-8" width="8" height="17" rx="4" fill="{ink}"/><rect x="8" y="-8" width="8" height="17" rx="4" fill="{ink}"/>"##),
        Mood::Busy => format!(r##"<path d="M-18 4q6-9 12 0M6 4q6-9 12 0" stroke="{ink}" stroke-width="3.600" fill="none" stroke-linecap="round"/>"##),
        Mood::Unwell => format!(r##"<path d="M-16-4l8 8M-8-4l-8 8M8-4l8 8M16-4l-8 8" stroke="{ink}" stroke-width="3.200" stroke-linecap="round"/>"##),
    };
    let _ = write!(t, r##"<circle cx="{cx}" cy="{cy}" r="43" fill="#fff" opacity=".16"/><circle cx="{cx}" cy="{cy}" r="36" fill="url(#ball)"/><ellipse cx="{:.0}" cy="{:.0}" rx="12" ry="6" fill="#fff" opacity=".75" transform="rotate(-28 {:.0} {:.0})"/><g transform="translate({cx} {:.0})">{eyes}</g>"##, cx - 13.0, cy - 21.0, cx - 13.0, cy - 21.0, cy + 1.0);
    if mood == Mood::Asleep {
        let _ = write!(t, r##"<g stroke="#fff" stroke-width="2.200" fill="none" stroke-linecap="round" stroke-linejoin="round" opacity=".85"><path d="M{0} {1}h8l-8 9h8"/><path d="M{2} {3}h6l-6 7h6" opacity=".7"/></g>"##, cx + 34.0, cy - 44.0, cx + 48.0, cy - 60.0);
    }
    for (i, a) in shown.iter().enumerate() {
        let ((x, y), r) = (at(places[i].0, places[i].1), if places[i].0 == 0 { 14.0_f32 } else { 18.0 });
        let _ = write!(t, r##"<circle cx="{x:.1}" cy="{y:.1}" r="{:.1}" fill="#fff" opacity=".2"/><circle cx="{x:.1}" cy="{y:.1}" r="{r}" fill="url(#p{i})"/><g transform="translate({:.1} {:.1}) scale({:.2})" fill="none" stroke="#fff" stroke-width="1.800" stroke-linecap="round" stroke-linejoin="round">{}</g>"##, r + 3.5, x - r * 0.68, y - r * 0.68, r * 1.36 / 24.0, area(a).1);
    }
    t += "</svg>";
    picture(t, 460.0, 270.0).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_text_can_be_read_on_each_sky() {
        let part = |v: f32| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        for day in [Day::Morning, Day::Noon, Day::Evening, Day::Night] {
            // The words end before the third colour.
            for c in &day.sky()[..2] {
                let light = 0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b);
                assert!(1.05 / (light + 0.05) > 7.0, "{day:?}");
            }
        }
        assert_eq!([4, 5, 11, 17, 22].map(Day::at), [Day::Night, Day::Morning, Day::Noon, Day::Evening, Day::Night]);
    }
}
