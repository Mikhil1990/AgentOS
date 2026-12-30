(() => {
  // The state of all fields of the page, also in shadow DOM (D101). It only reads. The program finds a
  // field in this list by its place on the screen. What stands in a field is only used to compare.
  const SEL = 'input,textarea,select,[contenteditable=""],[contenteditable=true],[role=textbox],[role=searchbox],[role=combobox],[role=spinbutton],[role=checkbox],[role=radio],[role=switch],[aria-haspopup=listbox]';
  const out = [], text = (e) => (e ? e.innerText || e.textContent || "" : "").replace(/\s+/g, " ").trim();
  const one = (e) => {
    const tag = e.localName, role = e.getAttribute("role"), type = tag === "input" ? e.type : "", r = e.getBoundingClientRect(), root = e.getRootNode();
    // The web components around it that keep the value themselves; what they have counts for the page.
    const hosts = [];
    for (let h = root.host; h && typeof h.value === "string"; h = h.getRootNode().host) hosts.push(h);
    const secret = type === "password";
    const box = type === "checkbox" || type === "radio" || ["checkbox", "radio", "switch"].includes(role);
    const o = { box: [r.x, r.y, r.width, r.height], checked: null, empty: null, untaken: false, error: null, format: null, group: null, value: null };
    let v = null;
    if (box) {
      // The question that this choice belongs to: "Yes" alone does not say what is confirmed (D106).
      let g = null;
      for (let at = e; at && !g; at = at.getRootNode().host) g = at.closest("fieldset,[role=radiogroup],[role=group]");
      if (g) {
        const by = (g.getAttribute("aria-labelledby") || "").split(/\s+/).filter(Boolean).map((i) => text(g.getRootNode().getElementById(i))).join(" ");
        o.group = (by || g.getAttribute("aria-label") || text(g.querySelector("legend"))).slice(0, 300) || null;
      }
      const h = hosts.find((h) => typeof h.checked === "boolean");
      o.checked = h ? h.checked : tag === "input" ? e.checked : e.getAttribute("aria-checked") === "true";
    } else if (type === "file") {
      o.empty = e.files.length === 0;
    } else if (tag === "select") {
      v = text(e.selectedOptions[0]);
      o.empty = !e.value || (e.selectedIndex === 0 && /^(\W*$|choose|select|please|bitte|no selection|--)/i.test(v));
    } else if (tag === "input" || tag === "textarea") {
      v = e.value;
      o.empty = !v.trim();
      o.untaken = !o.empty && hosts.some((h) => !h.value.trim());
    } else if (hosts.length) {
      v = text(e);
      o.empty = hosts.some((h) => !h.value.trim());
    } else if (e.isContentEditable || role === "textbox" || role === "searchbox") {
      v = text(e);
      o.empty = !v;
    } else {
      v = text(e);
    }
    const wrong = hosts.find((h) => ["Negative", "Error"].includes(h.valueState));
    const own = e.validity && !e.validity.valid && (e.validity.badInput || (!box && !o.empty));
    if (wrong || own || e.getAttribute("aria-invalid") === "true") {
      const ids = ((e.getAttribute("aria-errormessage") || "") + " " + (e.getAttribute("aria-describedby") || "")).split(/\s+/).filter(Boolean);
      const said = [wrong ? text(wrong.querySelector('[slot="valueStateMessage"]')) : "", ...ids.map((i) => text(root.getElementById && root.getElementById(i))), own ? e.validationMessage : ""];
      let t = secret ? "" : said.find(Boolean) || "";
      // A page may repeat the value in its message.
      if (v && v.trim().length > 1) t = t.split(v.trim()).join("…");
      o.error = t.slice(0, 120);
    }
    if (!secret && !box) {
      const h = hosts.find((h) => typeof h.formatPattern === "string" && h.formatPattern);
      o.format = h ? h.formatPattern : { date: "YYYY-MM-DD", month: "YYYY-MM", time: "HH:MM", "datetime-local": "YYYY-MM-DDTHH:MM" }[type] || e.placeholder || null;
      if (o.format) o.format = o.format.slice(0, 60);
      o.value = v;
    }
    return o;
  };
  const walk = (root) => {
    for (const e of root.querySelectorAll("*")) {
      if (e.matches(SEL)) out.push(one(e));
      if (e.shadowRoot) walk(e.shadowRoot);
    }
  };
  walk(document);
  return JSON.stringify(out);
})()
