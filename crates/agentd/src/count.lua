-- Counts what is in a document, for the check that nothing was lost (shape.rs, Counts).
function Pandoc(d)
  local n = { headings = 0, items = 0, tables = 0, heads = 0, links = 0, pictures = 0, notes = 0, html = 0 }
  local function add(k) return function() n[k] = n[k] + 1 end end
  local function list(l) n.items = n.items + #l.content end
  local function html(e) if not e.text:match("^%s*<!%-%-") then n.html = n.html + 1 end end
  d:walk({
    Header = add("headings"), Link = add("links"), Image = add("pictures"), Note = add("notes"),
    BulletList = list, OrderedList = list, RawBlock = html, RawInline = html,
    Table = function(t)
      n.tables = n.tables + 1
      local text = ""
      for _, r in ipairs(t.head.rows) do
        for _, c in ipairs(r.cells) do text = text .. pandoc.utils.stringify(c.contents) end
      end
      if text ~= "" then n.heads = n.heads + 1 end
    end,
  })
  local f = io.open("/tmp/out/counts", "w")
  for k, v in pairs(n) do f:write(k, " ", v, "\n") end
  f:close()
  -- The words of the text, one block a line. Numbers of lists are not text.
  local out = {}
  local function line(i)
    out[#out + 1] = pandoc.utils.stringify(pandoc.Plain(i:walk({ Image = function() return {} end, Math = function() return {} end, LineBreak = function() return pandoc.Space() end })))
  end
  for _, k in ipairs({ "title", "subtitle", "author", "date", "abstract" }) do
    if d.meta[k] then out[#out + 1] = pandoc.utils.stringify(d.meta[k]) end
  end
  local function block(b) line(b.content) end
  d:walk({ Para = block, Plain = block, Header = block, CodeBlock = function(b) out[#out + 1] = b.text end, LineBlock = function(b) for _, l in ipairs(b.content) do line(l) end end })
  f = io.open("/tmp/out/text", "w")
  f:write(table.concat(out, "\n"))
  f:close()
end
