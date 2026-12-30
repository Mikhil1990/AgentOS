//! The calendar through Calendula: finding, adding and deleting events. All times are said in the
//! zone of this computer; an event whose zone is not known says so. No invitations.

use agentos_core::types::{Data, Ordered, Outcome, Scalar};
use serde_json::Value;

use crate::actions::{Actions, Done, MAX_CHARS, MAX_ROWS, arg, blank, err, plain};
use crate::changes::{Op, Plan, Undo, bad, row, visible};
use crate::clock;
use crate::mail::trouble;
use crate::tool::digest;

const HINT_NO_EVENT: &str = "There is no such event now. Call calendar.find and use its handle.";
const HINT_NO_MAIN: &str = "There are several calendars, and none is set as the main one, so nothing was added and the user was not asked. Tell the user that calendar.default is missing in the settings file of Calendula (calendula.toml).";
const HINT_TIME: &str = "Give start and end as local time, YYYY-MM-DD HH:MM, or as YYYY-MM-DD for a whole day, without a time zone.";
/// Days that a search covers without `until`, and at most.
const USUAL_DAYS: i64 = 30;
const MAX_DAYS: i64 = 400;
const MAX_LONG: i64 = 366 * 86_400;

#[derive(Debug, Clone, PartialEq)]
pub enum Cal {
    /// `start` and `end` as the tool wants them.
    New { calendar: String, title: String, start: String, end: String, from: i64, until: i64 },
    /// `contents` is the whole entry, to bring it back.
    Delete { calendar: String, id: String, contents: String },
}

/// One event, or one day of a repeated one, in local time.
#[derive(Debug, Clone)]
struct Event {
    calendar: String,
    id: String,
    title: String,
    /// `2026-12-28 15:30`, or only the day. The end of a whole day is the last day.
    start: String,
    end: String,
    from: i64,
    until: i64,
    whole: bool,
    repeats: bool,
    /// The zone of the event is not known, so the hour may be wrong.
    unsure: Option<String>,
    /// Takes no time: cancelled, or marked as free.
    free: bool,
    guests: String,
    place: String,
    about: String,
}

/// A time as the model writes it: a day, or a day with hour and minute.
fn time(v: &str) -> Option<(String, Option<String>)> {
    let v = v.trim();
    let (day, rest) = v.split_at_checked(10)?;
    let num = |s: &str, form: &str| s.len() == form.len() && s.bytes().zip(form.bytes()).all(|(a, b)| if b == b'0' { a.is_ascii_digit() } else { a == b });
    if !num(day, "0000-00-00") {
        return None;
    }
    if rest.is_empty() {
        return Some((day.into(), None));
    }
    let t = rest.strip_prefix([' ', 'T'])?;
    let t = t.strip_suffix(":00").filter(|t| t.len() == 5).unwrap_or(t);
    num(t, "00:00").then(|| (day.into(), Some(t.into())))
}

impl Actions {
    fn calendula(&self, args: &[&str], input: &[u8]) -> Result<Value, Done> {
        let Some(c) = &self.calendar else { return Err(plain(err("unavailable", Some("The calendar is not set up. Tell the user.")))) };
        c.json(args, input, &self.cancel).map_err(trouble)
    }

    fn event(&self, calendar: &str, e: &Value) -> Option<Event> {
        let s = |k: &str| e[k].as_str().unwrap_or("").trim().to_string();
        let whole = e["allDay"].as_bool() == Some(true);
        let (start, end) = (s("start"), s("end"));
        let (start, end, from, until) = if whole {
            // Its end is the first day after it.
            let last = self.clock.day(&end, -1).filter(|d| *d >= start).unwrap_or_else(|| start.clone());
            let from = self.clock.of_local(&format!("{} 00:00", start.get(..10)?))?;
            let until = self.clock.of_local(&format!("{} 00:00", self.clock.day(&last, 1)?))?;
            (start, last, from, until)
        } else {
            let from = self.clock.seconds(&start)?;
            let until = self.clock.seconds(&end).unwrap_or(from);
            (self.clock.local(&start)?, self.clock.local(&end).unwrap_or(self.clock.local(&start)?), from, until)
        };
        let guests = e["attendees"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str().or(a["email"].as_str())).collect::<Vec<_>>().join(", ");
        Some(Event {
            calendar: calendar.into(),
            id: s("id"),
            title: s("summary"),
            start,
            end,
            from,
            until,
            whole,
            repeats: e["recurring"].as_bool() == Some(true),
            unsure: (e["zoneAssumed"].as_bool() == Some(true)).then(|| s("timeZone")),
            free: s("status").eq_ignore_ascii_case("cancelled") || s("transparency").eq_ignore_ascii_case("transparent") || s("busyStatus").eq_ignore_ascii_case("free"),
            guests,
            place: s("location"),
            about: s("description"),
        })
    }

    /// All events of all calendars that touch these local days, the first ones first. The number
    /// says how many entries could not be read.
    fn events(&self, since: &str, until: &str) -> Result<(Vec<Event>, usize), Done> {
        // The days of the tool are those of UTC, so ask for one more on both sides.
        let (a, b) = (self.clock.day(since, -1).unwrap_or(since.into()), self.clock.day(until, 1).unwrap_or(until.into()));
        let from = self.clock.of_local(&format!("{since} 00:00")).unwrap_or(0);
        let to = self.clock.of_local(&format!("{b} 00:00")).unwrap_or(i64::MAX);
        let (mut out, mut bad) = (Vec::new(), 0);
        for (c, ..) in self.calendars()? {
            let v = self.calendula(&["event", "list", "-k", &c, "--from", &a, "--to", &b], &[])?;
            bad += v["errors"].as_array().map_or(0, Vec::len);
            for e in v["events"].as_array().into_iter().flatten() {
                match self.event(&c, e) {
                    // One that ends at midnight is not on the next day; one without length counts.
                    Some(e) if e.from < to && (e.until > from || e.from >= from) => out.push(e),
                    Some(_) => {}
                    None => bad += 1,
                }
            }
        }
        out.sort_by(|a, b| (a.from, !a.whole, &a.title).cmp(&(b.from, !b.whole, &b.title)));
        Ok((out, bad))
    }

    /// Id, name, and whether the server calls it the main one.
    fn calendars(&self) -> Result<Vec<(String, String, bool)>, Done> {
        let v = self.calendula(&["calendar", "list"], &[])?;
        let l = v["calendars"].as_array().or(v.as_array()).cloned().unwrap_or_default();
        Ok(l.iter().filter_map(|c| {
            let id = c["id"].as_str()?;
            Some((id.into(), c["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or(id).into(), c["default"].as_bool() == Some(true)))
        }).collect())
    }

    /// Where a new event goes, as id and name: the calendar that the settings of the tool name, or
    /// the main one of the server, or the only one. Known before the user is asked.
    fn main_calendar(&self) -> Result<(String, String), Done> {
        let l = self.calendars()?;
        let set = self.calendar.as_ref().and_then(|c| std::fs::read_to_string(&c.config).ok()).and_then(|t| named_default(&t));
        if let Some(id) = set {
            // A name of the server for one of them, like Google's `primary`, is not in the list.
            let name = l.iter().find(|c| c.0 == id).map_or_else(|| id.clone(), |c| c.1.clone());
            return Ok((id, name));
        }
        match (l.iter().find(|c| c.2), l.as_slice()) {
            (Some(c), _) | (None, [c]) => Ok((c.0.clone(), c.1.clone())),
            (None, []) => Err(plain(err("unavailable", Some("The account has no calendar. Tell the user.")))),
            _ => Err(plain(err("unavailable", Some(HINT_NO_MAIN)))),
        }
    }

    fn event_row(&self, e: &Event) -> Ordered<Scalar> {
        let t = |k: &str, v: String| (k.to_string(), Scalar::Text(v.chars().take(MAX_CHARS).collect()));
        // Each day of a repeated event has a handle of its own.
        let h = self.handle_for('v', &format!("{}\n{}\n{}", e.calendar, e.id, e.start));
        self.call_it(&h, &format!("“{}”", e.title));
        let mut r = vec![t("h", h), t("title", e.title.clone()), t("start", self.clock.named(&e.start)), t("end", self.clock.named(&e.end))];
        for (k, v) in [("place", &e.place), ("attendees", &e.guests)] {
            if !v.is_empty() {
                r.push(t(k, v.clone()));
            }
        }
        for (k, on) in [("whole_day", e.whole), ("repeats", e.repeats)] {
            if on {
                r.push(t(k, "yes".into()));
            }
        }
        if e.unsure.is_some() {
            r.push(t("time_sure", "no".into()));
        }
        Ordered(r)
    }

    pub fn calendar_find(&self, args: &[(String, String)]) -> Done {
        let today = self.clock.minute(clock::now())[..10].to_string();
        let day = |k: &str| match arg(args, k).filter(|v| !v.trim().is_empty()) {
            None => Ok(None),
            Some(v) => time(v).and_then(|(d, _)| self.clock.day(&d, 0)).map(Some).ok_or_else(|| bad("since and until are days, as YYYY-MM-DD.")),
        };
        let (since, until) = match (day("since"), day("until")) {
            (Ok(s), Ok(u)) => (s, u),
            (Err(d), _) | (_, Err(d)) => return d,
        };
        let since = since.unwrap_or_else(|| until.clone().filter(|u| *u < today).unwrap_or(today));
        let until = until.unwrap_or_else(|| self.clock.day(&since, USUAL_DAYS).unwrap_or(since.clone()));
        if until < since {
            return bad("until is before since.");
        }
        if self.clock.day(&since, MAX_DAYS).is_some_and(|m| until > m) {
            return bad("Ask for a year at most.");
        }
        let (mut l, broken) = match self.events(&since, &until) {
            Ok(x) => x,
            Err(d) => return d,
        };
        let query = arg(args, "query").unwrap_or("").to_lowercase();
        let words: Vec<&str> = query.split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty()).collect();
        let all = l.len();
        l.retain(|e| {
            let t = format!("{} {} {} {}", e.title, e.place, e.guests, e.about).to_lowercase();
            words.iter().all(|w| t.contains(w))
        });
        let lost = (broken > 0).then(|| format!("{broken} entries of the calendar could not be read, so this list may not be complete. Tell the user."));
        if l.is_empty() {
            let h = if all > 0 { format!("{all} events from {since} to {until}, but none has these words. Try without query, or other days.") } else { format!("There is no event from {since} to {until}. Try other days, or tell the user.") };
            return plain(err("not_found", Some(&lost.unwrap_or(h))));
        }
        let more = l.len().saturating_sub(MAX_ROWS);
        let unsure = l.iter().take(MAX_ROWS).any(|e| e.unsure.is_some()).then(|| "Where time_sure is no, the time zone of the event is not known, so its hour may be wrong. Tell the user.".to_string());
        let rows = l.iter().take(MAX_ROWS).map(|e| self.event_row(e)).collect();
        let full = crate::actions::record(&l, |e| format!("{} {} {} {}", e.start, e.end, e.title, e.place), false);
        Done { shown: Outcome { data: Some(Data::Rows(rows)), more: (more > 0).then_some(more as u32), hint: lost.or(unsure), ..blank(true) }, full, policy: "allow", wish: None, to_claude: None }
    }

    /// The whole entry: its text, and its event (the first of a series).
    fn entry_of(&self, calendar: &str, id: &str) -> Result<(String, Value), Done> {
        let v = self.calendula(&["event", "read", "-k", calendar, "--", id], &[])?;
        let c = v["contents"].as_str().unwrap_or("").to_string();
        if c.is_empty() || !c.contains("BEGIN:VCALENDAR") {
            return Err(plain(err("unavailable", Some("This entry cannot be read, so it is left alone. Tell the user."))));
        }
        Ok((c, v["events"][0].clone()))
    }

    pub fn plan_calendar(&self, action: &str, args: &[(String, String)]) -> Result<Plan, Done> {
        let a = |k: &str| arg(args, k).unwrap_or("").trim();
        if action == "calendar.delete" {
            let key = self.key_of('v', a("event")).ok_or_else(|| plain(err("not_found", Some(HINT_NO_EVENT))))?;
            let mut p = key.splitn(3, '\n').map(str::to_string);
            let (Some(calendar), Some(id), Some(start)) = (p.next(), p.next(), p.next()) else { return Err(plain(err("not_found", Some(HINT_NO_EVENT)))) };
            let (contents, v) = self.entry_of(&calendar, &id)?;
            let e = self.event(&calendar, &v).ok_or_else(|| plain(err("not_found", Some(HINT_NO_EVENT))))?;
            // Moved since the list was made: the user would be asked about another time.
            if !e.repeats && e.start != start {
                return Err(plain(err("not_found", Some("The event was moved to another time after it was read. Call calendar.find again."))));
            }
            let mut rows = vec![row("Event", visible(&e.title, false)), row(if e.repeats { "First time" } else { "When" }, self.span(&e))];
            if e.repeats {
                rows.push(row("ALL ITS DAYS", format!("This event repeats. All of it is deleted, past and future days too, not only {}.", self.clock.named(&start))));
            }
            for (k, x) in [("Place", &e.place), ("Guests", &e.guests)] {
                if !x.is_empty() {
                    rows.push(row(k, visible(x, false)));
                }
            }
            if !e.guests.is_empty() {
                rows.push(row("Take care", "It has guests. Your calendar service may tell them, and an undo does not take that back."));
            }
            rows.push(row("Calendar", visible(&calendar, false)));
            let note = e.repeats.then(|| "All days of this repeated event were deleted. Tell the user so, and that it can be undone.".to_string());
            let target = format!("“{}”, {}", e.title, self.span(&e));
            let title = if e.repeats { "Delete a repeated event, ALL of its days" } else { "Delete an event" };
            return Ok(Plan { op: Op::Cal(Cal::Delete { calendar, id, contents }), title: title.into(), rows, texts: vec![], seen: vec![], changed: format!("deleted the event {target}"), target, note });
        }
        if !a("attendees").is_empty() {
            return Err(bad("Invitations are not possible yet. Tell the user, and offer to add the event without attendees."));
        }
        let title = a("title").split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            return Err(bad("The event needs a title."));
        }
        let no = || bad(HINT_TIME);
        let (day, hour) = time(a("start")).ok_or_else(no)?;
        let day = self.clock.day(&day, 0).ok_or_else(no)?;
        let end = if a("end").is_empty() { None } else { Some(time(a("end")).ok_or_else(no)?) };
        let zone = clock::zone();
        let mut e = Event { calendar: String::new(), id: String::new(), title: title.clone(), start: String::new(), end: String::new(), from: 0, until: 0, whole: hour.is_none(), repeats: false, unsure: None, free: false, guests: String::new(), place: String::new(), about: String::new() };
        let (start_arg, end_arg);
        match hour {
            None => {
                let last = match end {
                    None => day.clone(),
                    Some((d, None)) => self.clock.day(&d, 0).ok_or_else(no)?,
                    Some(_) => return Err(bad("start is a whole day, but end has an hour. Give both the same way.")),
                };
                let after = self.clock.day(&last, 1).ok_or_else(no)?;
                e.from = self.clock.of_local(&format!("{day} 00:00")).unwrap_or(0);
                e.until = self.clock.of_local(&format!("{after} 00:00")).unwrap_or(0);
                (start_arg, end_arg) = (day.clone(), after);
                (e.start, e.end) = (day, last);
            }
            Some(h) => {
                e.start = format!("{day} {h}");
                e.from = self.clock.of_local(&e.start).ok_or_else(|| bad("There is no such time on that day."))?;
                e.end = match end {
                    None => self.clock.minute(e.from + 3600),
                    Some((d, Some(h))) => format!("{d} {h}"),
                    Some((_, None)) => return Err(bad("start has an hour, but end is only a day. Give both the same way.")),
                };
                e.until = self.clock.of_local(&e.end).ok_or_else(|| bad("There is no such time on that day."))?;
                let z = |t: &str| format!("{zone}:{}", t.replace(' ', "T"));
                (start_arg, end_arg) = (z(&e.start), z(&e.end));
            }
        }
        if e.until <= e.from {
            return Err(bad("end must be after start."));
        }
        if e.until - e.from > MAX_LONG {
            return Err(bad("The event is longer than a year. Check the dates."));
        }
        let (calendar, name) = self.main_calendar()?;
        let mut rows = vec![row("Event", visible(&title, false)), row("When", self.span(&e)), row("Calendar", visible(&name, false)), row("Time zone", if e.whole { "a whole day has none".to_string() } else { zone })];
        if e.until < clock::now() {
            rows.push(row("Take care", "This time is in the past."));
        }
        if !e.whole {
            let (l, _) = self.events(&e.start[..10], &e.end[..10])?;
            let over: Vec<Event> = l.into_iter().filter(|x| !x.whole && !x.free && x.from < e.until && x.until > e.from).collect();
            if !over.is_empty() {
                let key = format!("{title}\n{start_arg}\n{end_arg}");
                // The first time the model hears of it, so that it can ask. If it comes again, the
                // user wants it, and the question says it too. Claude does not hear of it: only the user does.
                if !self.for_claude && self.warned(&key) {
                    let data = over.iter().take(MAX_ROWS).map(|x| self.event_row(x)).collect();
                    return Err(plain(Outcome { data: Some(Data::Rows(data)), ..err("conflict", Some("At this time there is something else, see data. Nothing was added. Ask the user with ask: add it all the same, or take another time? After a yes, make the same call again.")) }));
                }
                for x in &over {
                    rows.push(row("At the same time", visible(&format!("“{}”, {}", x.title, self.span(x)), false)));
                }
            }
        }
        let target = format!("“{title}”, {}", self.span(&e));
        Ok(Plan { op: Op::Cal(Cal::New { calendar, title, start: start_arg, end: end_arg, from: e.from, until: e.until }), title: "Add an event to the calendar".into(), rows, texts: vec![], seen: vec![], changed: format!("added the event {target}"), target, note: None })
    }

    /// `2026-12-28 Mon 15:30 to 16:30`
    fn span(&self, e: &Event) -> String {
        let a = self.clock.named(&e.start);
        let unsure = e.unsure.as_ref().map(|z| format!(" (the time zone “{}” is not known, so the hour may be wrong)", visible(z, false))).unwrap_or_default();
        let same = e.start.get(..10) == e.end.get(..10);
        match (e.whole, same) {
            (true, true) => format!("{a}, the whole day"),
            (true, false) => format!("{a} to {}, whole days", self.clock.named(&e.end)),
            (false, true) => format!("{a} to {}{unsure}", e.end.get(11..).unwrap_or("")),
            (false, false) => format!("{a} to {}{unsure}", self.clock.named(&e.end)),
        }
    }

    /// Does what the user said yes to.
    pub fn calendar_do(&self, c: &Cal, plan: &Plan) -> (Done, Option<Undo>) {
        let ok = |hint: Option<String>| plain(Outcome { changed: Some(plan.changed.clone()), hint, ..blank(true) });
        match c {
            Cal::New { calendar, title, start, end, from, until } => {
                let v = match self.calendula(&["event", "add", "-k", calendar, &format!("--summary={title}"), &format!("--start={start}"), &format!("--end={end}")], &[]) {
                    Ok(v) => v,
                    Err(d) => return (d, None),
                };
                let id = v["id"].as_str().unwrap_or("").to_string();
                let Ok((text, e)) = self.entry_of(calendar, &id) else { return (ok(Some("The event was added, but it cannot be undone from here. Tell the user.".into())), None) };
                let new = self.event(calendar, &e);
                // A wrong hour is worse than no event.
                if new.as_ref().is_none_or(|n| (n.from, n.until) != (*from, *until)) {
                    let gone = self.drop_event(calendar, &id).is_ok();
                    return (plain(err("failed", Some(if gone { "The calendar noted another time than the one asked for, so the event was taken out again. Tell the user." } else { "The calendar noted another time than the one asked for. The event is there with a wrong time. Tell the user." }))), None);
                }
                let undo = Undo::EventNew { calendar: calendar.clone(), id, digest: digest(text.as_bytes()), title: plan.target.clone() };
                let mut d = ok(None);
                if let Some(e) = new {
                    // What the calendar says now, not what was asked for.
                    let r = self.event_row(&e);
                    d.shown.data = Some(Data::Rows(vec![r]));
                }
                (d, Some(undo))
            }
            Cal::Delete { calendar, id, contents } => match self.calendula(&["event", "delete", "-k", calendar, "--", id], &[]) {
                Ok(_) => (ok(plan.note.clone()), Some(Undo::EventGone { calendar: calendar.clone(), contents: contents.clone(), title: plan.target.clone() })),
                Err(d) => (d, None),
            },
        }
    }

    /// The event of an earlier change, if it is still as it was.
    pub fn same_event(&self, calendar: &str, id: &str, was: &str) -> Result<(), Done> {
        match self.entry_of(calendar, id) {
            Ok((t, _)) if digest(t.as_bytes()) == was => Ok(()),
            Ok(_) => Err(plain(err("conflict", Some("The event was changed after that, so it is not removed. Tell the user.")))),
            Err(d) if d.shown.error.as_deref() == Some("not_found") => Err(plain(err("not_found", Some("The event is no longer in the calendar. Tell the user.")))),
            Err(d) => Err(d),
        }
    }

    /// Is an event with the same identity there again?
    pub fn event_is_back(&self, calendar: &str, contents: &str) -> bool {
        uid(contents).is_some_and(|u| self.calendula(&["event", "read", "-k", calendar, &format!("--uid={u}")], &[]).is_ok())
    }

    pub fn drop_event(&self, calendar: &str, id: &str) -> Result<(), String> {
        self.calendula(&["event", "delete", "-k", calendar, "--", id], &[]).map(|_| ()).map_err(|d| d.shown.hint.unwrap_or_default())
    }

    pub fn bring_back(&self, calendar: &str, contents: &str) -> Result<(), String> {
        self.calendula(&["event", "add", "-k", calendar, "-"], contents.as_bytes()).map(|_| ()).map_err(|d| d.shown.hint.unwrap_or_default())
    }
}

/// `calendar.default = "x"` in the settings of the tool. Two different ones (two accounts) = unknown.
fn named_default(toml: &str) -> Option<String> {
    let mut l: Vec<&str> = toml.lines().filter_map(|l| l.trim().strip_prefix("calendar.default")?.trim_start().strip_prefix('=')?.trim_start().strip_prefix('"')?.split('"').next()).filter(|v| !v.is_empty()).collect();
    l.dedup();
    if let [one] = l[..] { Some(one.into()) } else { None }
}

fn uid(ics: &str) -> Option<String> {
    let joined = ics.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    joined.lines().find_map(|l| l.strip_prefix("UID:")).map(|u| u.trim().to_string()).filter(|u| !u.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_of_the_model() {
        let ok = |v: &str| time(v).map(|(d, t)| format!("{d}/{}", t.unwrap_or_default())).unwrap_or("-".into());
        for (v, w) in [("2026-12-28", "2026-12-28/"), ("2026-12-28 15:30", "2026-12-28/15:30"), ("2026-12-28T15:30:00", "2026-12-28/15:30"), ("2026-12-28T15:30Z", "-"), ("2026-12-28T15:30:00+05:30", "-"), ("tomorrow at 3", "-"), ("28.12.2026", "-"), ("2026-12-28 3pm", "-"), ("", "-"), ("2026-12-2é", "-")] {
            assert_eq!(ok(v), w, "{v}");
        }
        for (t, w) in [("a = 1\n  calendar.default = \"my cal\" # x", Some("my cal")), ("# calendar.default = \"x\"", None), ("calendar.default = \"\"", None), ("calendar.default=\"a\"\ncalendar.default=\"b\"", None), ("calendar.defaults = \"x\"", None)] {
            assert_eq!(named_default(t).as_deref(), w, "{t}");
        }
        assert_eq!(uid("BEGIN:VEVENT\r\nUID:ab\r\n cd\r\nX:1").as_deref(), Some("abcd"));
    }
}
