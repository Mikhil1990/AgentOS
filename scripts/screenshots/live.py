# Puts the made-up steps into a request that is stuck now, so that the picture shows its buttons.
import json, os, sqlite3, time
c = sqlite3.connect("/home/demo/.local/share/agentos/history.db", timeout=10)
i = c.execute("select max(id) from requests where end_kind is null").fetchone()[0]
c.execute("delete from calls where turn_id in (select id from turns where request_id = ?)", (i,))
c.execute("delete from turns where request_id = ?", (i,))
t = int(time.time() * 1000) - 141000
c.execute("update requests set workflow = 'form-jobs-example', version = 3, started_ms = ?, run_ms = ? where id = ?", (t, t, i))
c.execute("update events set detail = 'error on the page' where request_id = ? and kind = 'waits for the owner'", (i,))
exec(open("/s/steps.py").read())
