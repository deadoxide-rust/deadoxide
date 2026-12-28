-- world tables of every kind a save keeps, and some it leaves out
for i = 1, 14 do
    local t = ModData.getOrCreate("table " .. i .. (i % 3 == 0 and " é" or ""))
    t.name = "n" .. i
    t[i] = i / 3
    t.nested = { a = { b = i, [2] = "two" }, empty = {}, yes = true, no = false }
    t.skipped = function() end
    t[1.5] = -0.0
end
ModData.remove("table 5")
ModData.getOrCreate("table 5").back = 1e300
ModData.add("shared", ModData.get("table 1"))
