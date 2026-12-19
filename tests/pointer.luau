local p, q = game.Players.Player1, game.Players.Player2
local world = headless.clientGame(p)
local root = world.Players.LocalPlayer.PlayerGui
local gui = Instance.new("ScreenGui", root)
local group = Instance.new("Frame", gui)
group.Size = UDim2.fromOffset(100, 100)
local last
local function button(parent, name, z)
	local b = Instance.new("TextButton", parent)
	b.Size = UDim2.fromOffset(100, 50)
	b.Name, b.ZIndex = name, z
	b.Activated:Connect(function()
		assert(not last, "multiple activations")
		last = name
	end)
	return b
end
local a = button(group, "A", 10)
local b = button(gui, "B", 2)
local center = Vector2.new(50, 83)
local function tap(expected, target)
	last = nil
	headless.tap(p, target or center)
	assert(last == expected, tostring(last))
end
local function blocked(reason)
	last = nil
	local ok, err = pcall(headless.tap, p, a)
	assert(not ok and string.find(err, reason) and not last, tostring(err))
end
gui.ZIndexBehavior = Enum.ZIndexBehavior.Sibling
tap("B")
blocked("covered by .*B")
gui.ZIndexBehavior = Enum.ZIndexBehavior.Global
tap("A")
local front = Instance.new("ScreenGui", root)
front.DisplayOrder = 1
local cover = button(front, "Cover", 1)
cover.BackgroundTransparency, cover.TextTransparency = 1, 1
tap("Cover")
blocked("covered by .*Cover")
cover.Active = false
local observed = false
cover.InputBegan:Connect(function()
	observed = true
end)
tap("A")
assert(observed)
cover.Active, cover.Interactable = true, false
tap("A")
front.Enabled = false
cover.Interactable = true
tap("A")
group.Visible = false
blocked("hidden")
tap("B")
group.Visible = true
gui.Enabled = false
blocked("hidden")
tap(nil)
gui.Enabled = true
group.ClipsDescendants = true
group.Size = UDim2.fromOffset(20, 50)
blocked("clipped")
tap("B")
group.ClipsDescendants = false
tap("A")
group.Size = UDim2.fromOffset(100, 100)
local hide = a.MouseButton1Down:Connect(function()
	group.Visible = false
end)
blocked("hidden")
hide:Disconnect()
group.Visible = true
group.Rotation = 90
tap("B", Vector2.new(10, 83))
tap("A", a)
local uis = world:GetService("UserInputService")
assert((uis:GetMouseLocation() - Vector2.new(75, 108)).Magnitude < 0.001)
group.Rotation = 0
a.Position = UDim2.fromOffset(99999, 0)
blocked("off screen")
a.Position = UDim2.fromOffset(0, 0)

local other = headless.clientGame(q):GetService("UserInputService")
local types = {}
other.LastInputTypeChanged:Connect(function(kind)
	assert(other:GetLastInputType() == kind)
	table.insert(types, kind.Name)
end)
headless.tap(q, center, "touch")
headless.key(q, Enum.KeyCode.E, true)
assert(table.concat(types, ",") == "Touch,Keyboard", "missing device change")
assert(uis:GetLastInputType() == Enum.UserInputType.MouseButton1)
headless.client(q, [[game:GetService("UserInputService").InputBegan:Connect(function() error("wrong client") end)]])
local order = {}
for _, event in { "MouseButton1Down", "MouseButton1Up", "MouseButton1Click", "Activated" } do
	a[event]:Connect(function()
		table.insert(order, event)
	end)
end
local input, processed, changed, ended
uis.InputBegan:Connect(function(i, taken)
	assert(i:IsA("InputObject") and i.UserInputState == Enum.UserInputState.Begin)
	input, processed = i, taken
end)
uis.InputChanged:Connect(function(i, taken)
	assert(i.UserInputState == Enum.UserInputState.Change)
	changed, processed = i, taken
end)
uis.InputEnded:Connect(function(i, taken)
	assert(i == input and i.UserInputState == Enum.UserInputState.End)
	ended, processed = i, taken
end)
tap("A", a)
assert(processed and ended == input and input.UserInputType == Enum.UserInputType.MouseButton1)
assert(table.concat(order, ",") == "MouseButton1Down,MouseButton1Up,MouseButton1Click,Activated")
local outside = Vector2.new(300, 200)
last = nil
headless.pointer(p, "down", center)
assert(processed)
assert(not pcall(headless.pointer, p, "up", center, "touch"))
assert(not pcall(headless.pointer, p, "down", center))
headless.pointer(p, "move", outside)
assert(not processed and changed.UserInputType == Enum.UserInputType.MouseMovement)
assert(uis:GetMouseLocation() == outside and uis:GetMouseDelta() == outside - center)
headless.pointer(p, "up", outside)
assert(not last and not processed and ended == input and ended.Position == Vector3.new(300, 142, 0))
local taps = 0
uis.TouchTap:Connect(function(points, taken)
	assert(not taken and points[1] == Vector2.new(300, 142))
	taps += 1
end)
headless.tap(p, outside, "touch")
assert(taps == 1)
local touches = {}
for _, name in { "TouchStarted", "TouchMoved", "TouchEnded" } do
	uis[name]:Connect(function(i, taken)
		assert(i == input and taken == processed)
		table.insert(touches, name)
	end)
end
headless.pointer(p, "down", outside, "touch")
assert(not processed and input.UserInputType == Enum.UserInputType.Touch)
headless.pointer(p, "move", center, "touch")
assert(processed and changed == input and input.Position == Vector3.new(50, 25, 0))
assert(input.Delta == Vector3.new(-250, -117, 0))
headless.pointer(p, "up", center, "touch")
assert(table.concat(touches, ",") == "TouchStarted,TouchMoved,TouchEnded")
assert(taps == 1 and ended == input and not last and uis:GetMouseLocation() == outside)
headless.scroll(p, outside, -2)
assert(not processed and changed.UserInputType == Enum.UserInputType.MouseWheel)
assert(changed.Position == Vector3.new(300, 142, -2))
for _, amount in { math.huge, 0 / 0, 1e100 } do
	assert(not pcall(headless.scroll, p, center, amount), "invalid wheel amount accepted")
end
assert(uis:GetMouseLocation() == outside)
local cas = world:GetService("ContextActionService")
local phases = {}
cas:BindAction("world", function(_, phase, i)
	assert(i.UserInputType == Enum.UserInputType.MouseButton1)
	table.insert(phases, phase.Name)
	return Enum.ContextActionResult.Sink
end, false, Enum.UserInputType.MouseButton1)
headless.tap(p, outside)
assert(processed and table.concat(phases, ",") == "Begin,End", "pointer skipped context action")
cas:UnbindAction("world")
a.MouseButton1Click:Connect(function()
	a:Destroy()
end)
ended = nil
headless.tap(p, a)
assert(ended == input and processed and not a.Parent)
assert(headless.clientGame(q):GetService("UserInputService"):GetMouseLocation() == Vector2.zero)
