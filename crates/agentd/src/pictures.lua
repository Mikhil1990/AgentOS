-- A picture that is not there would stop Typst. Its caption stays, and it is counted as lost.
function Image(i)
  local name = i.src:gsub("%%20", " ")
  local f = io.open(name, "rb")
  if f then
    f:close()
    i.src = name
    return i
  end
  f = io.open("/tmp/out/gone", "a")
  f:write(i.src, "\n")
  f:close()
  return i.caption
end
