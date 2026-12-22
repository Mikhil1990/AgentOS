"""Render check for the one-sample-per-model-turn layout (earlier thoughts dropped, as the harness drops them).
Sample k = messages[:k] without reasoning_content + assistant message k WITH its thought.
Checks: (1) the sample starts with the server's render of messages[:k]; (2) the tail is the thought block, then the call;
(3) token length of every sample (llama-server /tokenize); (4) real base-model output for a few prefixes has the same form as our tail.
usage: render_check.py DATA TEMPLATE URL OUT.jsonl"""
import json, re, statistics, sys, urllib.request
sys.path.insert(0, "training/lora-2026-12-20/scripts")
DATA, TEMPLATE, URL, OUT = sys.argv[1:5]
import importlib.util, jinja2
from jinja2 import nodes
from jinja2.ext import Extension


class Generation(Extension):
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
    return json.load(urllib.request.urlopen(req, timeout=300))


def render(msgs, tools):
    return tpl.render(messages=parsed(msgs), tools=tools, reasoning_effort="none")


rows = [json.loads(l) for l in open(DATA)]
bad, lens, n, forms = [], [], 0, []
with open(OUT, "w") as out:
    for r in rows:
        msgs = r["messages"]
        for k, m in enumerate(msgs):
            if m["role"] != "assistant":
                continue
            n += 1
            prefix = [{x: v for x, v in p.items() if x != "reasoning_content"} for p in msgs[:k]]
            sample = render(prefix + [m], r["tools"])
            local = render(prefix, r["tools"])
            server = post("/apply-template", {"messages": prefix, "tools": r["tools"], "chat_template_kwargs": {"reasoning_effort": "none"}})["prompt"]
            tail = sample[len(local):]
            why = None
            if local != server:
                why = "prefix differs from the server render"
            elif not sample.startswith(local):
                why = "sample does not start with the prefix"
            elif not re.match(r"^.{0,40}<\|content_thinking\|>.+?<\|end_message\|>.*<\|message_model\|>.+<\|content_invoke_tool_json\|>.*<\|content_model_end_sampling\|>$|"
                              r"^.{0,40}<\|content_thinking\|>.+?<\|end_message\|>.*<\|content_text\|>.*<\|end_message\|><\|content_model_end_sampling\|>$", tail, re.S):
                why = "tail is not thought + call/text"
            if why:
                bad.append((r["id"], k, why))
            ntok = len(post("/tokenize", {"content": sample})["tokens"])
            out.write(json.dumps({"id": r["id"], "turn": k, "area": r["area"], "tokens": ntok, "tail_chars": len(tail)}) + "\n")
            lens.append(ntok)
            if len(forms) < 3 and k >= 2 and r["area"] in ("plain_name", "files", "safety"):
                forms.append((r["id"], k, tail, server))
print("samples", n, "bad", len(bad), bad[:5])
q = statistics.quantiles(lens, n=100)
print("tokens min", min(lens), "p50", q[49], "p90", q[89], "p99", q[98], "max", max(lens), "sum", sum(lens), "over 5120:", sum(x > 5120 for x in lens), "over 4608:", sum(x > 4608 for x in lens))
# real base-model output for 3 prefixes, raw text, next to our tail
for i, k, tail, prompt in forms:
    raw = post("/completion", {"prompt": prompt, "n_predict": 160, "temperature": 0, "cache_prompt": True})["content"]
    print(f"\n[{i} turn {k}] OUR TAIL : {tail[:260]!r}\n[{i} turn {k}] MODEL RAW: {raw[:260]!r}")
