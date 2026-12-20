import json, sys, urllib.request, statistics
import jinja2
from jinja2.ext import Extension
from jinja2 import nodes

DATA, TEMPLATE, URL = sys.argv[1], sys.argv[2], sys.argv[3]


class Generation(Extension):
    # HF registers {% generation %}; for a text render it only emits its body
    tags = {"generation"}

    def parse(self, parser):
        lineno = next(parser.stream).lineno
        body = parser.parse_statements(["name:endgeneration"], drop_needle=True)
        return nodes.CallBlock(self.call_method("_render"), [], [], body).set_lineno(lineno)

    def _render(self, caller):
        return caller()


def tojson(x, ensure_ascii=False, indent=None, separators=None, sort_keys=False):
    return json.dumps(x, ensure_ascii=ensure_ascii, indent=indent, separators=separators, sort_keys=sort_keys)


def raise_exception(msg):
    raise jinja2.exceptions.TemplateError(msg)


env = jinja2.Environment(trim_blocks=True, lstrip_blocks=True, extensions=[Generation, "jinja2.ext.loopcontrols"])
env.filters["tojson"] = tojson
env.globals["raise_exception"] = raise_exception
tpl = env.from_string(open(TEMPLATE).read())


def parsed(messages):
    out = []
    for m in messages:
        m = dict(m)
        if m.get("tool_calls"):
            m["tool_calls"] = [{**tc, "function": {**tc["function"], "arguments": json.loads(tc["function"]["arguments"])}} for tc in m["tool_calls"]]
        out.append(m)
    return out


def post(path, body):
    req = urllib.request.Request(URL + path, data=json.dumps(body).encode(), headers={"Content-Type": "application/json"})
    return json.load(urllib.request.urlopen(req, timeout=120))


rows = [json.loads(l) for l in open(DATA)]
lens, mism, total_asst = [], [], 0
nprefix = 0
for r in rows:
    msgs = r["messages"]
    full = tpl.render(messages=parsed(msgs), tools=r["tools"], reasoning_effort="none")
    for k, m in enumerate(msgs):
        if m["role"] != "assistant":
            continue
        nprefix += 1
        local = tpl.render(messages=parsed(msgs[:k]), tools=r["tools"], reasoning_effort="none")
        server = post("/apply-template", {"messages": msgs[:k], "tools": r["tools"], "chat_template_kwargs": {"reasoning_effort": "none"}})["prompt"]
        if local != server or not full.startswith(local):
            i = next((j for j, (a, b) in enumerate(zip(local, server)) if a != b), min(len(local), len(server)))
            mism.append((r["id"], k, i, local[max(0, i - 60):i + 60], server[max(0, i - 60):i + 60], full.startswith(local)))
    n = len(post("/tokenize", {"content": full})["tokens"])
    lens.append((n, r["id"], r["area"], len(full)))
print("prefixes checked", nprefix)
lens.sort()
ns = [x[0] for x in lens]
print("examples", len(ns), "mismatches", len(mism))
for m in mism[:5]:
    print("MISMATCH", m)
q = statistics.quantiles(ns, n=100)
print("tokens min", ns[0], "p50", q[49], "p90", q[89], "p99", q[98], "max", ns[-1], "sum", sum(ns))
print("chars/token", round(sum(x[3] for x in lens) / sum(ns), 2))
print("longest 3", lens[-3:])
print("shortest", lens[0])
