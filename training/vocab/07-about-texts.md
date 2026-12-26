# Tool `about` texts v0

Status: draft for review (Track 1, test set session, deliverable 1). Applies D25, D29, D36, D37, D43. Source of the `about` field in both call formats (05). Every case and every generated sample uses this text, word for word.

## Rules

- One sentence (rarely two) on what the tool does, then the kind note. At most 20 words, kind note included.
- Plain, familiar verbs (D36). No word about approval, policy or the user saying yes (04: the model does not see the policy).
- Argument hints (`handle or path`, closed value lists, `?` for optional) are not in `about`. The renderer adds them from the Arguments column of `01`, so A and B show the same facts.
- `settings.set` keys: shown as a closed value list on `key` (`key=volume|mute|...` in A, `enum` in B), like every other closed list. The 14 keys do not fit in 20 words. This replaces the line in `05` that put the key list in the `about` text.

**Kind note**, from the Kind and Undo columns of `01`:

| Kind | Undo | Note |
|---|---|---|
| read, none | – | `Read only.` |
| change or risky | yes | `Changes state; undo available.` |
| change | no | `Changes state.` |
| risky | no, or partial (`shell.run`: files only) | `Hard to undo.` |

`ask`, `reply` and `suggest` (kind none) take `Read only.`: they change nothing, and a fifth note would be one more thing to learn. `calendar.create` takes the note of its base kind (change, undo yes); the `about` says that invites go out.

## Table

| Action | about |
|---|---|
| `files.find` | Find files or folders by name or text in the home folder. Read only. |
| `files.get` | Show details of one file or folder: size, type, dates. Read only. |
| `files.read` | Read lines of text from a file, also PDF and office files. Read only. |
| `files.open` | Open a file in its default app or a chosen app. Changes state. |
| `files.create` | Create a new file or folder, with optional text content. Changes state; undo available. |
| `files.write` | Write text to a file, replacing it or adding to the end. Changes state; undo available. |
| `files.edit` | Replace one piece of text in a file with new text. Changes state; undo available. |
| `files.move` | Move or rename a file or folder. Changes state; undo available. |
| `files.copy` | Copy a file or folder to a new place. Changes state; undo available. |
| `files.compress` | Pack a file or folder into a zip or tar archive. Changes state; undo available. |
| `files.extract` | Unpack an archive into a folder. Changes state; undo available. |
| `files.delete` | Move a file or folder to the trash. Changes state; undo available. |
| `apps.find` | List apps that are installed or running. Read only. |
| `apps.get` | Show details of one app: version, state, open windows. Read only. |
| `apps.open` | Start an app, or bring it forward if it runs. Changes state. |
| `apps.close` | Quit an app and close all its windows. Changes state. |
| `apps.install` | Install an app from the app store. Changes state; undo available. |
| `apps.remove` | Uninstall an app. Changes state; undo available. |
| `windows.find` | List open windows, by title, app or workspace. Read only. |
| `windows.get` | Show details of one window: title, app, workspace, state. Read only. |
| `windows.focus` | Bring a window to the front and give it focus. Changes state. |
| `windows.close` | Close one window. Changes state. |
| `windows.move` | Move a window to another workspace. Changes state; undo available. |
| `windows.set` | Minimize, maximize, restore, make fullscreen, or snap a window left or right. Changes state; undo available. |
| `settings.find` | Find system settings by name or topic. Read only. |
| `settings.get` | Show the current value of one system setting. Read only. |
| `settings.set` | Set one system setting to a new value. Changes state; undo available. |
| `context.find` | Find recent files, apps and web pages the user worked with. Read only. |
| `context.get` | Show details of one recent item. Read only. |
| `approval.find` | List requests that wait for the user, or all past requests. Read only. |
| `approval.get` | Show details and status of one request to the user. Read only. |
| `undo.find` | List recent changes that can be undone. Read only. |
| `undo.apply` | Undo one earlier change by its undo id. Changes state. |
| `system.get` | Show system facts: OS, CPU, memory, disk, battery, network, uptime, updates, time. Read only. |
| `processes.find` | List running processes, with CPU and memory use. Read only. |
| `processes.close` | Stop a running process. Hard to undo. |
| `disks.find` | List disks and USB drives, with size and free space. Read only. |
| `disks.open` | Mount a disk or USB drive so its files can be used. Changes state. |
| `disks.close` | Unmount a disk or USB drive so it can be removed safely. Changes state. |
| `network.find` | List Wi-Fi networks in range and the current connection. Read only. |
| `network.open` | Connect to a Wi-Fi network. Changes state; undo available. |
| `services.find` | List background services, with running or failed state. Read only. |
| `services.get` | Show the status of one background service. Read only. |
| `services.open` | Start a background service. Changes state; undo available. |
| `services.close` | Stop a background service. Changes state; undo available. |
| `logs.find` | Find system log lines, by service, time and level. Read only. |
| `power.set` | Lock, suspend, restart or shut down the computer. Hard to undo. |
| `clipboard.get` | Show the text on the clipboard. Read only. |
| `clipboard.set` | Put text on the clipboard. Changes state; undo available. |
| `screen.get` | Read the text and elements on screen or in one window. Read only. |
| `notifications.find` | List recent notifications. Read only. |
| `notifications.create` | Show a notification to the user. Changes state. |
| `web.open` | Open a web page in the browser. Changes state. |
| `web.get` | Download a web page and return its text. Read only. |
| `email.find` | Find email messages by words, folder or date. Read only. |
| `email.get` | Show one email message in full. Read only. |
| `email.create` | Write an email draft, new or as a reply. Nothing is sent. Changes state; undo available. |
| `email.send` | Send an email draft. Hard to undo. |
| `contacts.find` | Find people in the address book. Read only. |
| `contacts.get` | Show the details of one contact. Read only. |
| `calendar.find` | Find calendar events by words or dates. Read only. |
| `calendar.create` | Add a calendar event. With attendees, invites go out to them. Changes state; undo available. |
| `calendar.delete` | Delete a calendar event. Changes state; undo available. |
| `reminders.find` | List reminders, open or done. Read only. |
| `reminders.create` | Add a reminder, with an optional due time. Changes state; undo available. |
| `reminders.close` | Mark a reminder as done. Changes state; undo available. |
| `notes.find` | Find notes by words. Read only. |
| `notes.get` | Show one note in full. Read only. |
| `notes.create` | Create a new note. Changes state; undo available. |
| `notes.set` | Add text to a note, or replace its text. Changes state; undo available. |
| `media.get` | Show what music or video plays now. Read only. |
| `media.set` | Play, pause, stop, or skip to the next or previous track. Changes state; undo available. |
| `print.create` | Print a file. Changes state. |
| `printers.find` | List printers. Read only. |
| `devices.find` | List Bluetooth, USB, camera, audio and display devices. Read only. |
| `devices.get` | Show the details and state of one device. Read only. |
| `devices.open` | Connect a device, for example Bluetooth headphones. Changes state. |
| `devices.close` | Disconnect a device. Changes state. |
| `gui.click` | Click an element on screen, from screen.get. Changes state. |
| `gui.type` | Type text, into an element from screen.get or the focused field. Changes state. |
| `gui.key` | Press a key or key combination, for example ctrl+s. Changes state. |
| `ask` | Ask the user a question and wait for the answer. Read only. |
| `reply` | Send a message to the user and end the turn. Read only. |
| `suggest` | Recommend a next step to the user. Nothing runs. Read only. |
| `tools.find` | Find more tools by what they do. Found tools stay available. Read only. |
| `shell.run` | Run a shell command. Say in reason what it does. Hard to undo. |
| `tabs.find` | List open browser tabs, by words in the title or address. Read only. |
| `tabs.get` | Read the text of a browser tab, or list its links, buttons and fields. Read only. |
| `tabs.focus` | Switch to a browser tab and bring its window to the front. Changes state. |
| `tabs.close` | Close one browser tab. Changes state. |
| `tabs.set` | Reload a tab, go back or forward, pin or unpin it, mute or unmute it. Changes state. |
| `page.click` | Click a link or button in a web page, from tabs.get. Changes state. |
| `page.type` | Type text into a field in a web page, and optionally send the form. Changes state. |
| `web.find` | Search the web and return the top results with their addresses. Read only. |
| `web.download` | Download a file from a web address into a folder. Changes state; undo available. |
| `bookmarks.find` | Find saved browser bookmarks by words. Read only. |
| `bookmarks.create` | Save a web address as a browser bookmark. Changes state; undo available. |
| `docs.create` | Create a new office document, spreadsheet or presentation. Changes state; undo available. |
| `docs.edit` | Replace one piece of text in an office document with new text. Changes state; undo available. |
| `docs.write` | Add text to an office document, at the end or after given text. Changes state; undo available. |
| `docs.set` | Make text in an office document bold, italic, a heading or a bullet. Changes state; undo available. |
| `docs.export` | Save an office file in another format, for example PDF or docx. Changes state; undo available. |
| `sheets.get` | Read cells from a spreadsheet, by range or matching text. Read only. |
| `sheets.set` | Set one spreadsheet cell to a value or a formula. Changes state; undo available. |
| `slides.get` | List the slides of a presentation with their titles. Read only. |
| `slides.create` | Add a slide to a presentation, with a title and text. Changes state; undo available. |
| `screen.create` | Take a screenshot of the screen or one window and save it. Changes state; undo available. |
| `images.edit` | Rotate or resize an image. Changes state; undo available. |
| `trash.find` | List files in the trash, with where they came from. Read only. |
| `trash.restore` | Put a file from the trash back where it was. Changes state; undo available. |
| `claude.find` | Find earlier sessions of the user with Claude, by words or date. Read only. |
| `page.fill` | Fill several fields of one web page; one line each: e5 = value. Sends nothing. Changes state. |
| `claude.get` | Read one session with Claude: what the user asked and what Claude did. Read only. |
