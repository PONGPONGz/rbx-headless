return function(host, headless, ui)
	local states = host.instanceTable()
	local function state(service)
		states[service] = states[service] or {}
		return states[service]
	end
	host.method("UserInputService", "GetMouseLocation", function(service)
		return state(service).position or headless.mouseLocation or Vector2.zero
	end)
	host.method("UserInputService", "GetMouseDelta", function(service)
		return state(service).delta or headless.mouseDelta or Vector2.zero
	end)

	local function contains(entry, point)
		local clip = entry.clip
		if point.X < clip[1] or point.Y < clip[2] or point.X >= clip[3] or point.Y >= clip[4] then
			return false
		end
		local d = point - entry.center
		local c, s = math.cos(math.rad(entry.angle)), math.sin(math.rad(entry.angle))
		local half = entry.box.size * 0.5
		return math.abs(c * d.X + s * d.Y) <= half.X
			and math.abs(c * d.Y - s * d.X) <= half.Y
			and half.X > 0
			and half.Y > 0
	end

	-- Walk back through paint order. Passive overlays still observe GuiObject input.
	local function hit(player, point, button)
		local entries, target = {}, nil
		ui.walk(player, function(entry)
			table.insert(entries, entry)
			if entry.obj == button then
				target = entry
			end
		end)
		if button then
			assert(target, button.Name .. " is hidden or outside this client's PlayerGui")
			point = target.center
			assert(contains(target, point), button.Name .. " is off screen or clipped")
			assert(button.Active and button.Interactable, button.Name .. " is inactive or non-interactable")
		end
		local observers = {}
		for i = #entries, 1, -1 do
			local entry = entries[i]
			local g = entry.obj
			if contains(entry, point) then
				table.insert(observers, g)
				if g.Active and g.Interactable then
					if button and g ~= button then
						error(button.Name .. " is covered by " .. g:GetFullName(), 3)
					end
					return point, g, observers
				end
			end
		end
		return point, nil, observers
	end

	local function send(player, action, point, device, amount, button)
		assert(device == nil or device == "mouse" or device == "touch", "Expected mouse or touch")
		assert(
			button or (typeof(point) == "Vector2" and point.Magnitude < math.huge),
			"Expected a finite Vector2 position"
		)
		local world = headless.clientGame(player)
		local service = world:GetService("UserInputService")
		local client = state(service)
		local touch = device == "touch"
		local down, up = action == "down", action == "up"
		local held = client.held
		if down then
			assert(not held, "Pointer already down")
		elseif up or touch then
			assert(held and held.touch == touch, "No matching pointer down")
		end
		local pos, control, observers = hit(world.Players.LocalPlayer, point, button)
		local screen = pos - ui.inset()
		local previous = if touch then held and held.position else client.position or headless.mouseLocation
		local delta = pos - (previous or pos)
		if not touch then
			client.position, client.delta = pos, delta
		end
		local data
		if up or (touch and not down) then
			data = held.input
		else
			data = Instance.new("InputObject")
			data.KeyCode = Enum.KeyCode.None
			data.UserInputType = if touch
				then Enum.UserInputType.Touch
				elseif down then Enum.UserInputType.MouseButton1
				elseif amount then Enum.UserInputType.MouseWheel
				else Enum.UserInputType.MouseMovement
		end
		data.Position = Vector3.new(screen.X, screen.Y, amount or 0)
		data.Delta = Vector3.new(delta.X, delta.Y, 0)
		data.UserInputState = if down
			then Enum.UserInputState.Begin
			elseif up then Enum.UserInputState.End
			else Enum.UserInputState.Change
		if down then
			client.held = { input = data, control = control, position = pos, touch = touch }
		elseif up then
			client.held = nil
		elseif touch then
			held.moved = held.moved or pos ~= held.position
			held.position = pos
		end

		local event = if down then "InputBegan" elseif up then "InputEnded" else "InputChanged"
		host.onClient(player, function()
			for _, g in observers do
				g[event]:fire(data)
			end
			if control and control:IsA("GuiButton") then
				if down then
					control.MouseButton1Down:fire(screen.X, screen.Y)
				elseif up then
					control.MouseButton1Up:fire(screen.X, screen.Y)
					if held.control == control then
						control.MouseButton1Click:fire()
						control.Activated:fire(data, 1)
					end
				end
			end
			service[event]:fire(data, control ~= nil)
			if touch then
				local name = if down then "TouchStarted" elseif up then "TouchEnded" else "TouchMoved"
				service[name]:fire(data, control ~= nil)
				if up and not held.moved and held.position == pos and held.control == control then
					if control then
						control.TouchTap:fire({ screen })
					end
					service.TouchTap:fire({ screen }, control ~= nil)
				end
			end
		end)
		return pos, control
	end

	function headless.pointer(player, action, point, device)
		assert(action == "down" or action == "move" or action == "up", "Expected down, move or up")
		send(player, action, point, device)
	end
	function headless.tap(player, target, device)
		local button = typeof(target) == "Instance" and target
		assert(not button or button:IsA("GuiButton"), "Expected a GuiButton")
		local pos = send(player, "down", target, device, nil, button)
		local _, released = send(player, "up", pos, device)
		if button and released ~= button then
			-- A down handler may have changed the layout. Diagnose after releasing the pointer.
			hit(headless.clientGame(player).Players.LocalPlayer, nil, button)
			error(button.Name .. " moved before release", 2)
		end
	end
	function headless.scroll(player, point, amount)
		assert(type(amount) == "number" and math.abs(amount) < math.huge, "Expected a finite wheel amount")
		send(player, "scroll", point, "mouse", amount)
	end
end
