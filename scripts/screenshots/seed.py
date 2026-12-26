# A made-up history: workflows of each kind, and a form that got stuck. All names and values are invented.
import json, os, sqlite3, sys, time
D = "/home/demo/.local/share/agentos"; now = int(time.time() * 1000)
def mark(t):
    h = 0xcbf29ce484222325
    for b in " ".join(t.split()).rstrip(" *:").lower().encode(): h = ((h ^ b) * 0x100000001b3) & (2**64 - 1)
    return f"{h:016x}"
PAGES = ["Sign in", "Personal data", "Address", "Education and work", "Documents", "Review"]
SITE = "jobs.example"; NAME = "form-jobs-example"
os.makedirs(D + "/workflows/web", exist_ok=True); os.makedirs(D + "/workflows/sites", exist_ok=True)
def form(known, finished, start, own, notes):
    return f'''name: {NAME}
title: "Apply on jobs.example"
when: "For requests to fill in and send the application form on jobs.example."
examples: ["Apply for the job on jobs.example for me", "Fill in the jobs.example form and stop before you send it"]
inputs:
  - name: "address"
    about: "the web address in REQUEST"
asks:
  - name: "start_date"
    question: {json.dumps(start)}
    options: ["In two weeks", "Next month"]
    keep: each
  - name: "how_did_you_hear"
    question: "How did you hear about us?"
    options: ["Web site", "A friend"]
    keep: always
    answer: "Web site"
steps:
  - action: web.open
    args: {{url: "<address>"}}
    note: ""
  - action: tabs.get
    args: {{what: "elements"}}
    note: "only when the fields did not come with the last result"
  - action: page.fill
    note: "all fields that are required and empty"
  - action: page.click
    note: "the button that leads on"
  - action: reply
    note: "say what the last page says"
check: ""
own: {json.dumps(own)}
learned: "from Claude"
state: checked
form:
  site: "{SITE}"
  finished: {str(finished).lower()}
  pages: {json.dumps([mark(p) for p in PAGES[:known]])}
  notes: {json.dumps([{"page": mark(p), "text": t} for p, t in notes])}
'''
LONG = "On which day could you start to work with us, if you get the job?"
CV = ("Documents", "Give only the CV. No cover letter.")
TEXTS = [form(5, False, LONG, [], []), form(6, True, LONG, [], []), form(6, True, "When can you start?", ["Write all dates as day/month/year, such as 31/12/2026.", "Leave optional fields empty, unless my request says something about them."],
    [("Education and work", "The start date must be a full date. Work it out from my answer: in two weeks means today and 14 days."), CV])]
def save(area, name, text): os.makedirs(f"{D}/workflows/{area}", exist_ok=True); open(f"{D}/workflows/{area}/{name}.yaml", "w").write(text)
save("web", NAME, TEXTS[-1])
# The other cards of the list: new, not finished, paused, and a file that is not right.
save("web", "look-up-a-fact", '''name: look-up-a-fact
title: "Look something up on the web"
when: "For questions about facts, prices or opening times that are not in my files."
examples: ["How deep is Lake Baikal?"]
inputs:
  - name: "thing"
    about: "what I want to know"
asks:
  - name: "source"
    question: "Which kind of page do you trust for this?"
    options: ["Any page", "Only official pages"]
    keep: always
    answer: "Only official pages"
steps:
  - action: web.find
    args: {query: "<thing>"}
    note: ""
  - action: web.open
    args: {url: "<from step 1: the address of the best page>"}
    note: "take the next one if it does not open"
  - action: reply
    note: "one sentence, and the page it is from"
check: "the number stands on the page"
own: ["Give the unit with each number."]
learned: "from Claude"
state: new
''')
# One with as many steps as there can be, long examples and notes: the hardest one to draw.
save("web", "open-an-application", '''name: open-an-application
title: "Open the application of a job"
when: "For requests to apply for a job from the link of its page, where the button leads to the site of the company. It goes as far as the first page of the form. Not for looking for jobs."
examples: ["Apply for this job for me: open the link, press the button and go on at the site of the company", "Start my application for the baker job on this page, and stop when it wants a sign-in", "Open this job page and take me to the application form"]
inputs:
  - name: "job_url"
    about: "The full address of the job page. It stands in the request as a link."
asks:
  - name: "profile_sharing"
    question: "If the job board wants to send your profile to the company first, what should I do?"
    options: ["Turn it off, then go on", "Leave it on and go on", "Stop there"]
    keep: each
steps:
  - action: web.open
    args: {url: "<job_url>"}
    note: "If the page says that the job is closed, go to the last step and say so."
  - action: tabs.get
    args: {tab: "<from step 1: the handle of the tab>", what: "elements", match: "Apply"}
    note: "Look for the button that leads to the site of the company. Do not take links to other jobs that only have Apply in their name."
  - action: page.click
    args: {element: "<from step 2: the handle of the button that leads to the company>"}
    note: "Click only once. If a new tab opens, skip steps 4 and 5."
  - action: tabs.get
    args: {tab: "<from step 1: the handle of the tab>", what: "text"}
    note: "A question about your profile may be open."
  - action: page.click
    args: {element: "<from step 4: the handle of Continue>"}
    note: "Follow <profile_sharing>. To stop, do not click and go to the last step."
  - action: tabs.get
    args: {tab: "<from step 5: the handle of the new tab>", what: "elements", match: "Apply"}
    note: ""
  - action: reply
    args: {text: "where it stopped, the address of that page, and that nothing was sent"}
    note: "Copy the address and the name of the job as they stand on the page."
learned: "from Claude"
state: new
''')
save("web", "form-permits-example", f'''name: form-permits-example
title: "Fill in the form on permits.example"
when: "For requests to fill in the parking permit form on permits.example."
inputs:
  - name: "address"
    about: "the web address in REQUEST"
steps:
  - action: web.open
    args: {{url: "<address>"}}
  - action: page.fill
learned: "from Claude"
state: new
form:
  site: "permits.example"
  finished: false
  pages: {json.dumps([mark("Your car"), mark("Your street")])}
''')
save("files", "newest-invoice", '''name: newest-invoice
title: "Read the newest invoice"
when: "For questions about the last invoice in Documents."
steps:
  - action: files.find
    args: {query: "invoice", folder: "~/Documents", sort: "modified"}
  - action: files.read
    args: {file: "<from step 1: the newest file>"}
  - action: reply
learned: "from Claude"
state: checked
''')
save("email", "unread-today", '''name: unread-today
title: "Say which mails are unread"
when: "For questions about new mail."
steps:
  - action: email.find
    args: {unread: "yes"}
  - action: reply
learned: "from Claude"
state: paused
''')
save("files", "tidy-downloads", '''name: tidy-downloads
title: "Tidy the Downloads folder"
when: "For requests to put the files in Downloads into folders."
steps:
  - action: files.find
    args: {folder: "~/Downloads", type: "<kind>"}
  - action: files.move
learned: "from Claude"
state: new
''')
open(f"{D}/workflows/sites/{SITE}.yaml", "w").write(f'site: "{SITE}"\npages:\n' + "".join(f'  - finished: 2\n    headings: [{{label: "{p}", mark: "{mark(p)}"}}]\n    next_failed: 0\n    fields: []\n' for p in PAGES))
c = sqlite3.connect(D + "/history.db")
c.execute("insert or ignore into setups values (1, 0, 'demo')")
def req(text, kind, answer, ago, secs, wf=None, ver=None, claude=False, why=None):
    b = now - ago
    return c.execute("insert into requests (setup_id, started_ms, run_ms, ended_ms, request, end_kind, answer, program, workflow, version, teacher, why) values (1,?,?,?,?,?,?,'agentos',?,?,?,?)", (b, b, b + int(secs * 1000), text, kind, answer, wf, ver, "claude" if claude else None, why)).lastrowid, b
R = "Apply for the gardener job on jobs.example"
DAY = 86400000
req("Find the newest invoice in Documents and tell me the total", "reply", "The newest invoice has a total of 35 EUR.", 9 * DAY, 9, "newest-invoice")
# Earlier runs of the form: age in days, seconds, version, with Claude, the page where it stopped.
OLD = [("florist", 8, 262, 1, True, None), ("baker", 7, 238, 1, False, "Education and work"), ("cook", 6, 214, 1, False, None), ("driver", 5, 171, 2, False, "Address"), ("painter", 4, 186, 2, False, None), ("tailor", 3, 190, 2, False, None), ("miller", 2, 122, 2, False, "Education and work"), ("carpenter", 1, 158, 3, False, None), ("potter", .15, 149, 3, False, None)]
for job, age, secs, ver, claude, stop in OLD:
    i, t = req(f"Apply for the {job} job on jobs.example", "stopped" if stop else "reply", "" if stop else "The application was sent.", int(age * DAY), secs, NAME, ver, claude, "error on the page" if stop else None)
    pages = PAGES[:PAGES.index(stop) + 1] if stop else PAGES
    for n, p in enumerate(pages, 1):
        bad = p == stop; o = {"ok": not bad, **({"error": "failed", "data": [{"handle": "e1", "label": "Start date", "problem": "the page shows an error"}]} if bad else {})}
        a, b = t + int(secs * 1000 * (n - 1) / len(pages)), t + int(secs * 1000 * n / len(pages))
        tt = c.execute("insert into turns (request_id, n, started_ms, ended_ms, body) values (?,?,?,?,'{}')", (i, n, a, a + 1000)).lastrowid
        c.execute("insert into calls (turn_id, started_ms, ended_ms, action, args, args_used, policy, result_shown, page) values (?,?,?,'page.fill','{}',?,'ask: yes',?,?)", (tt, a + 1000, b, json.dumps({"fields": "e1 = x"}), "<result>" + json.dumps(o) + "</result>", p))
    if job == "miller": req("How deep is Lake Baikal? Look it up on the web", "reply", "Lake Baikal is 1,642 m deep.", int(1.5 * DAY), 14, "look-up-a-fact")
for n, age, by, what in [(1, 8, "claude", "Claude did this form and found the words for it"), (2, 5.5, "app", "6 pages known"), (3, 1.2, "owner", "Shorter question about the start date")]:
    c.execute("insert into versions (name, n, t_ms, made_by, what, text) values (?,?,?,?,?,?)", (NAME, n, now - int(age * DAY), by, what, TEXTS[n - 1]))
m, _ = req("Which unread mails came today?", "reply", "Two mails.", 7300000, 11, "unread-today")
c.execute("update requests set rating = 'wrong' where id = ?", (m,))
for ago, action, target, state, res in [(7200000, "docs.create", "~/Documents/recipe.md", "done", "Created ~/Documents/recipe.md"), (7100000, "calendar.create", "Dentist", "denied", ""), (6000000, "files.move", "~/Documents/old plan.txt", "undone", "Moved old plan.txt to ~/Documents/Archive"), (5000000, "email.create", "Mail to the garden club", "done", "Saved a draft to the garden club"), (3000000, "sheets.set", "~/Documents/budget.ods", "failed", "The file is open in another program")]:
    q, _ = req({"docs.create": "Write my soup recipe into a document", "calendar.create": "Put the dentist into my calendar", "files.move": "Move the old plan into the archive", "email.create": "Write to the garden club that I come on Friday", "sheets.set": "Put 35 into the budget for seeds"}[action], "reply", "Done.", ago, 12)
    c.execute("insert into changes (request_id, t_ms, action, args, target, question, state, ended_ms, result, undo) values (?,?,?,'{}',?,'',?,?,?,?)", (q, now - ago, action, target, state, now - ago, res, "{}" if state == "done" and action == "docs.create" else None))
i, t = req(R, "stopped", "I had to stop at the page \"Education and work\": the start date was not taken.", 400000, 141, NAME, 3, False, "error on the page")
n = 0
def step(action, args, secs, page=None, rows=None, err=None, hint=None, policy="allow", said=None, think="", q=None):
    global n, t; n += 1; ok = err is None
    tt = c.execute("insert into turns (request_id, n, started_ms, ended_ms, body, thinking) values (?,?,?,?,'{}',?)", (i, n, t, t + int(secs * 600), think)).lastrowid
    o = {"ok": ok}
    if err: o["error"] = err
    if rows: o["data"] = rows
    if hint: o["hint"] = hint
    k = c.execute("insert into calls (turn_id, started_ms, ended_ms, action, args, args_used, policy, user_answer, result_shown, page) values (?,?,?,?,?,?,?,?,?,?)", (tt, t + int(secs * 600), t + int(secs * 1000), action, "{}", json.dumps(args), policy, said, q if q else "<result>" + json.dumps(o) + "</result>", page)).lastrowid
    if q: c.execute("insert into questions (request_id, call_id, t_ms, text, options, answered_ms, answer) values (?,?,?,?,'',?,?)", (i, k, t + int(secs * 600), args["question"], t + int(secs * 900), q))
    t += int(secs * 1000)
F = lambda l: [{"handle": h, "role": "field", "label": x} for h, x in l]
Y = dict(policy="ask: yes", said="yes")
step("web.open", {"url": "https://jobs.example/gardener"}, 6, "Sign in", F([("e1", "Email *"), ("e2", "Password *"), ("e3", "Sign in")]), think="The request names jobs.example, so I open the address and sign in first.")
step("page.fill", {"fields": "e1 = vault:email\ne2 = saved password"}, 9, "Sign in", **Y)
step("page.click", {"element": "e3"}, 4, "Sign in", F([("e4", "First name *"), ("e5", "Last name *"), ("e6", "Mobile number *"), ("e7", "Date of birth *"), ("e8", "Preferred name"), ("e9", "Next")]), **Y)
step("page.fill", {"fields": "e4 = vault:first_name\ne5 = vault:last_name\ne6 = vault:mobile\ne7 = vault:date_of_birth"}, 17, "Personal data", **Y)
step("page.click", {"element": "e9"}, 4, "Personal data", F([("e10", "Country *"), ("e11", "City *"), ("e12", "Postal code *"), ("e9", "Next")]), **Y)
step("page.fill", {"fields": "e10 = vault:country\ne11 = vault:city\ne12 = 1234"}, 15, "Address", [{"handle": "e12", "label": "Postal code *", "problem": "the page wants 5 digits"}], "failed", policy="ask: yes, but it failed", said="yes")
step("page.fill", {"fields": "e12 = vault:postal_code"}, 8, "Address", **Y)
step("page.click", {"element": "e9"}, 4, "Address", F([("e13", "Nationality *"), ("e14", "Highest level of education *"), ("e15", "Years of experience *"), ("e16", "Start date *"), ("e9", "Next")]), **Y)
step("ask", {"question": "When can you start?"}, 21, "Education and work", policy="asked the user", q="In two weeks", think="The start date is not in My data, so I ask for it.")
step("page.fill", {"fields": "e13 = vault:nationality\ne14 = Vocational training\ne15 = 6\ne16 = In two weeks"}, 22, "Education and work", [{"handle": "e16", "label": "Start date *", "problem": "the page shows an error, it wants a date such as 31/12/2026"}], "failed", policy="ask: yes, but it failed", said="yes", think="All four fields are required. I fill in the answer of the user as the start date.")
step("page.fill", {"fields": "e16 = 2 weeks"}, 13, "Education and work", [{"handle": "e16", "label": "Start date *", "problem": "the page shows an error, it wants a date such as 31/12/2026"}], "failed", policy="ask: yes, but it failed", said="yes")
c.commit()
