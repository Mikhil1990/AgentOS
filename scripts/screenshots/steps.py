# The made-up steps of the form that got stuck. `c` = the history, `i` = the number of the request, `t` = when it began.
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
