-- Makes a document plain enough to read as text: no anchors and sizes, simple tables, the title as
-- the first line. U+E0A7 marks a table row that is a header (shape.rs, mark_heads).
local MARK = utf8.char(0xE0A7)
local str = pandoc.utils.stringify

local function clean(inlines)
  return inlines:walk({ Str = function(s) return pandoc.Str((s.text:gsub(MARK, ""))) end })
end

local cell

-- A table inside a cell has no place in Markdown: its text stays, one cell after the other.
local function flat(t)
  local s, out = pandoc.utils.to_simple_table(t), pandoc.Inlines({})
  local function add(r)
    for _, c in ipairs(r) do
      if #out > 0 then out:extend({ pandoc.Space(), pandoc.Str("/"), pandoc.Space() }) end
      out:extend(cell(c))
    end
  end
  add(s.headers)
  for _, r in ipairs(s.rows) do add(r) end
  return pandoc.Plain(out)
end

function cell(blocks)
  blocks = pandoc.Blocks(blocks):map(function(b) return b.t == "Table" and flat(b) or b end)
  local i = pandoc.utils.blocks_to_inlines(blocks, { pandoc.Str(" "), pandoc.Str("/"), pandoc.Str(" ") })
  return i:walk({ LineBreak = function() return pandoc.Space() end, SoftBreak = function() return pandoc.Space() end })
end

function Span(s) return s.content end
function Image(i) return pandoc.Image(i.caption, i.src, i.title) end

-- The rows as they look: a merged cell takes all its places, so that every value stays under its
-- own heading.
local function grid(rows, wide)
  local out, full = {}, {}
  for y, r in ipairs(rows) do
    out[y] = out[y] or {}
    local x = 1
    for _, c in ipairs(r.cells) do
      while full[y .. ":" .. x] do x = x + 1 end
      for dy = 0, c.row_span - 1 do
        for dx = 0, c.col_span - 1 do full[(y + dy) .. ":" .. (x + dx)] = true end
      end
      if x <= wide then out[y][x] = cell(c.contents) end
      x = x + c.col_span
    end
    for n = 1, wide do out[y][n] = out[y][n] or pandoc.Inlines({}) end
  end
  return out
end

local function text(row)
  local s = ""
  for _, c in ipairs(row) do s = s .. str(c) end
  return s
end

function Table(t)
  local all, heads = pandoc.List({}), #t.head.rows
  all:extend(t.head.rows)
  for _, b in ipairs(t.bodies) do
    all:extend(b.head)
    all:extend(b.body)
  end
  all:extend(t.foot.rows)
  local s = pandoc.utils.to_simple_table(t)
  local head, rows, given = nil, {}, false
  for n, r in ipairs(grid(all, #t.colspecs)) do
    local first = n <= heads or text(r):find(MARK, 1, true)
    if first and not given and text(r) ~= "" then
      given, head = true, r
    elseif text(r) ~= "" then
      table.insert(rows, r)
    end
  end
  local function plain(row)
    local out = {}
    for n, c in ipairs(row) do out[n] = { pandoc.Plain(clean(c)) } end
    return out
  end
  s.headers = plain(head or {})
  for n, r in ipairs(rows) do rows[n] = plain(r) end
  s.rows = rows
  s.widths = {}
  for n = 1, #s.aligns do s.widths[n] = 0 end
  local new = pandoc.utils.from_simple_table(s)
  if not head then
    -- Else Pandoc makes the first row the header.
    local empty = {}
    for n = 1, #t.colspecs do empty[n] = pandoc.Cell({}) end
    new.head = pandoc.TableHead({ pandoc.Row(empty) })
  end
  return new
end

function Pandoc(d)
  local first = {}
  for _, k in ipairs({ "title", "subtitle", "author", "date", "abstract" }) do
    local v = d.meta[k]
    if v then
      local list = pandoc.utils.type(v) == "List" and v or { v }
      for _, x in ipairs(list) do
        if str(x) ~= "" then table.insert(first, pandoc.Para({ pandoc.Str(str(x)) })) end
      end
    end
  end
  d.blocks = pandoc.Blocks(first) .. d.blocks
  d.meta = {}
  return d:walk({ Str = function(s) return pandoc.Str((s.text:gsub(MARK, ""))) end })
end
