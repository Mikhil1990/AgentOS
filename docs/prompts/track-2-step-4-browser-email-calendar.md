# Track 2: browser, email and calendar

State on 2026-12-25: tools tried in a container without network, on made-up data. Nothing is built or installed. The rules of `track-2-daily-app.md` hold.

## What the trial showed

| Tool | Works | Does not work, or watch out |
|---|---|---|
| agent-browser 0.45.1 with Firefox 162 (26 MB, Apache-2.0) | Start 1.4 s, then 3 to 100 ms per command: open, list of page elements with handles, tabs, fill, click, back, reload. Works with its own Firefox and with one that is already running | `read` also returns **text that is hidden on the page**: use `snapshot`, which leaves it out. White text on white still shows. A page with an error (404) counts as opened. A running Firefox: no downloads. Its own Firefox: new empty profile each time, so no logins. A long page gave 96,000 characters: must be cut |
| Himalaya 3.0.0 (24 MB, MIT or Apache-2.0) | On a local Maildir, 4 to 18 ms: list, search, read, JSON; reading did not mark the mail as read | No sending without a sending account (seen). Saving a draft works with `--save Drafts`. HTML mail and real servers not tried |
| Calendula 1.0.0 (17 MB, MIT or Apache-2.0) | On a local calendar folder, 10 to 15 ms: add, list by days, JSON; a weekly event is shown on each of its days | `event search` does not work on a folder: filter the list ourselves. Local times come out marked as UTC (`Z`). Its flags cannot make a repeated event. Change and delete work |

Files: `/var/tmp/agentos-step5` (`c.sh`, `w/web.sh`, `w/pim.sh`, `*.log`).

## Proposed plan

1. **Browser, read only:** `tabs.find`, `tabs.get`, `tabs.focus`, `web.open`. In a separate Firefox profile "AgentOS", which stays between uses; the person logs in only where they want help.
2. **Browser, acting:** `page.click`, `page.type`. Asks before every action. Password and card fields are refused by the service, from the field itself.
3. **Email, read and draft:** `email.find`, `email.get`, `email.create`. `email.send` last, always with the full text and the address in the question.
4. **Calendar:** `calendar.find`, `calendar.create`, `calendar.delete`, with undo. No invitations at first.

Text from pages and mails is data from strangers: never in a hint, and after reading it every action still asks.

Open: `web.find` needs a search service; where passwords for real accounts are kept (keyring); which accounts.
