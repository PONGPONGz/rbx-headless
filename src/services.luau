-- Local state and events shared by server scripts and simulated clients.
return function(host, env, heartbeat, signal)
	local method, property = host.method, host.property
	local headless = env.headless
	local limits = {}
	headless.missingAssets = {}
	headless.limits = limits
	function host.limit(name)
		limits[name] = (limits[name] or 0) + 1
	end
	for class, names in
		{
			ProximityPromptService = {
				"PromptTriggered",
				"PromptShown",
				"PromptHidden",
				"PromptButtonHoldBegan",
				"PromptButtonHoldEnded",
			},
			TextChatCommand = { "Triggered" },
			TeleportService = { "TeleportInitFailed", "LocalPlayerArrivedFromTeleport" },
			Instance = {
				"AncestryChanged",
				"ChildRemoved",
				"DescendantRemoving",
				"Destroying",
				"Changed",
				"AttributeChanged",
			},
			Player = { "Chatted", "Idled", "OnTeleport" },
			ProximityPrompt = {
				"Triggered",
				"TriggerEnded",
				"PromptShown",
				"PromptHidden",
				"PromptButtonHoldBegan",
				"PromptButtonHoldEnded",
			},
			ClickDetector = { "MouseClick", "RightMouseClick", "MouseHoverEnter", "MouseHoverLeave" },
			Tool = { "Activated", "Deactivated", "Equipped", "Unequipped" },
			Humanoid = {
				"HealthChanged",
				"Seated",
				"Climbing",
				"Swimming",
				"PlatformStanding",
				"GettingUp",
				"FallingDown",
			},
			GuiButton = { "Activated", "MouseButton1Click", "MouseButton1Down", "MouseButton1Up", "MouseButton2Click" },
			GuiObject = {
				"TouchTap",
				"SelectionLost",
				"SelectionGained",
				"MouseEnter",
				"MouseLeave",
				"InputBegan",
				"InputChanged",
				"InputEnded",
			},
			UserInputService = {
				"InputBegan",
				"InputEnded",
				"InputChanged",
				"JumpRequest",
				"LastInputTypeChanged",
				"TouchStarted",
				"TouchMoved",
				"TouchEnded",
				"TouchTap",
				"WindowFocused",
				"WindowFocusReleased",
			},
			MarketplaceService = { "PromptProductPurchaseFinished", "PromptPurchaseFinished" },
			GuiService = { "MenuOpened", "MenuClosed" },
			Players = { "PlayerChatted" },
			Sound = { "Ended", "Loaded", "Played", "Stopped" },
			AudioPlayer = { "Ended", "Looped" },
		}
	do
		for _, key in names do
			property(class, key, function(o)
				return host.event(o, key)
			end)
		end
	end
	local stepEvents, stepConns, binds = {}, {}, {}
	host.onRetire(function(o)
		local conns = stepConns[o]
		if conns then
			for _, conn in conns do
				conn:Disconnect()
			end
			stepConns[o] = nil
		end
		local events = stepEvents[o]
		if events then
			for _, ev in events do
				ev:disconnectAll()
			end
			stepEvents[o] = nil
		end
		local list = binds[o]
		if list then
			for _, conn in list do
				conn:Disconnect()
			end
			binds[o] = nil
		end
	end)
	for _, name in { "RenderStepped", "PreRender", "PreSimulation", "PostSimulation", "Stepped" } do
		property("RunService", name, function(service)
			if host.isRemoved(service) then
				return signal()
			end
			local events = stepEvents[service]
			if not events then
				events = {}
				stepEvents[service] = events
			end
			if not events[name] then
				local s = signal()
				events[name] = s
				local conns = stepConns[service]
				if not conns then
					conns = {}
					stepConns[service] = conns
				end
				conns[name] = heartbeat:Connect(function(dt)
					if name == "Stepped" then
						s:fire(env.time(), dt)
					else
						s:fire(dt)
					end
				end)
			end
			return events[name]
		end)
	end
	method("RunService", "UnbindFromRenderStep", function(service, key)
		local list = binds[service]
		if list and list[key] then
			list[key]:Disconnect()
			list[key] = nil
		end
	end)
	method("RunService", "BindToRenderStep", function(service, key, priority, fn)
		assert(service:IsClient(), "BindToRenderStep requires a client")
		if host.isRemoved(service) then
			return
		end
		service:UnbindFromRenderStep(key)
		binds[service] = binds[service] or {}
		binds[service][key] = service.RenderStepped:Connect(fn)
	end)
	local groups, blocked = { Default = 0 }, {}
	method("PhysicsService", "RegisterCollisionGroup", function(_, name)
		assert(type(name) == "string" and #name > 0 and not groups[name], "Invalid or duplicate collision group")
		local n = 0
		for _ in groups do
			n += 1
		end
		assert(n < 32, "Collision group limit reached")
		groups[name] = n
	end)
	method("PhysicsService", "IsCollisionGroupRegistered", function(_, name)
		return groups[name] ~= nil
	end)
	method("PhysicsService", "GetRegisteredCollisionGroups", function()
		local rows = {}
		for key in groups do
			table.insert(rows, { name = key })
		end
		table.sort(rows, function(a, b)
			return a.name < b.name
		end)
		return rows
	end)
	method("PhysicsService", "CollisionGroupSetCollidable", function(_, a, b, value)
		assert(groups[a] and groups[b] and type(value) == "boolean", "Invalid collision groups or flag")
		blocked[a] = blocked[a] or {}
		blocked[b] = blocked[b] or {}
		blocked[a][b], blocked[b][a] = not value, not value
	end)
	function host.collidable(a, b)
		return not (blocked[a] and blocked[a][b])
	end
	method("PhysicsService", "CollisionGroupsAreCollidable", function(_, a, b)
		return host.collidable(a, b)
	end)
	method("BasePart", "CanCollideWith", function(a, b)
		return a.CanCollide and b.CanCollide and host.collidable(a.CollisionGroup, b.CollisionGroup)
	end)
	method("BasePart", "CanSetNetworkOwnership", function(p)
		return not p.Anchored
	end)
	method("BasePart", "SetNetworkOwnershipAuto", function(p)
		p:SetNetworkOwner(nil)
	end)
	method("BasePart", "GetPivot", function(p)
		return p.CFrame * p.PivotOffset
	end)
	method("BasePart", "PivotTo", function(p, cf)
		p.CFrame = cf * p.PivotOffset:Inverse()
	end)
	method("Player", "IsFriendsWith", function(p, id)
		return (headless.friends or {})[p.UserId .. ":" .. id] == true
	end)
	method("Player", "GetRankInGroup", function(p, id)
		return (headless.ranks or {})[p.UserId .. ":" .. id] or 0
	end)
	method("Player", "IsInGroup", function(p, id)
		return p:GetRankInGroup(id) > 0
	end)
	method("Players", "GetNameFromUserIdAsync", function(ps, id)
		return assert(ps:GetPlayerByUserId(id), "Offline user unavailable").Name
	end)
	method("Player", "DistanceFromCharacter", function(p, v)
		return if p.Character then (p.Character:GetPivot().Position - v).Magnitude else 0
	end)
	method("InsertService", "LoadAsset", function(_, id)
		local model = (headless.assets or {})[id]
		if not model and host.localModel then
			local content = host.localModel(id)
			if content then
				local container = Instance.new("Model")
				for _, item in content do
					item.Parent = container
				end
				return container
			end
		end
		if not model then
			headless.missingAssets[tostring(id)] = true
			host.limit("missingAsset")
			error("Missing local asset fixture for " .. id, 2)
		end
		return model:Clone()
	end)
	method("Sound", "Play", function(s)
		s.Playing = true
		s.Played:fire()
	end)
	method("Sound", "Stop", function(s)
		s.Playing = false
		s.TimePosition = 0
		s.Stopped:fire()
	end)
	method("Sound", "Pause", function(s)
		s.Playing = false
	end)
	method("Sound", "Resume", function(s)
		s.Playing = true
	end)
	-- Strong keys: a playing instance in the tree may have no Luau references.
	local audioPlaying = host.instanceTable()
	method("AudioPlayer", "Play", function(player)
		if host.isRemoved(player) then
			return
		end
		audioPlaying[player] = true
	end)
	method("AudioPlayer", "Stop", function(player)
		audioPlaying[player] = nil
	end)
	method("ReplicatedFirst", "RemoveDefaultLoadingScreen", function(self)
		self:SetAttribute("LoadingScreenRemoved", true)
	end)
	local ui = host.layout(headless, host)
	host.ui = ui
	method("GuiService", "GetGuiInset", function()
		return ui.inset(), Vector2.zero
	end)
	method("BadgeService", "UserHasBadgeAsync", function()
		error("Badge ownership is unavailable in headless sessions")
	end)
	local core = host.instanceTable()
	method("StarterGui", "SetCoreGuiEnabled", function(s, key, value)
		if host.isRemoved(s) then
			return
		end
		core[s] = core[s] or {}
		core[s][key] = value
	end)
	method("StarterGui", "GetCoreGuiEnabled", function(s, key)
		return not core[s] or core[s][key] ~= false
	end)
	method("SoundService", "PlayLocalSound", function(_, s)
		s:Play()
	end)
	local device = {
		MouseBehavior = Enum.MouseBehavior.Default,
		MouseDeltaSensitivity = 1,
		MouseEnabled = true,
		KeyboardEnabled = true,
		TouchEnabled = false,
		GamepadEnabled = false,
		VREnabled = false,
		AccelerometerEnabled = false,
		GyroscopeEnabled = false,
		MouseIconEnabled = true,
		PreferredInput = Enum.PreferredInput.KeyboardAndMouse,
	}
	method("BasePart", "GetVelocityAtPosition", function(p, point)
		return p.AssemblyLinearVelocity + p.AssemblyAngularVelocity:Cross(point - p.AssemblyCenterOfMass)
	end)
	-- Strong keys: an instance in the tree may have no Luau references.
	local overrides = host.instanceTable()
	local function attachmentBase(o)
		local parent = o.Parent
		return if parent and parent:IsA("BasePart") then parent.CFrame else CFrame.identity
	end
	local function attachmentLocal(o)
		local ok, cf = pcall(function()
			return o.CFrame
		end)
		return if ok and cf then cf else CFrame.identity
	end
	-- Lune forgets which object a stored Content refers to, so keep the original.
	-- Strong keys: an instance in the tree may have no Luau references.
	local contentRefs = host.instanceTable()
	local images = host.instanceTable()
	-- Older property names that write the same value as a Content property.
	local contentNames =
		{ Image = "ImageContent", Texture = "ColorMapContent", TextureContent = "ColorMapContent", ColorMap = "ColorMapContent" }
	function host.cloned(original, copy)
		if next(contentRefs) == nil then
			return
		end
		contentRefs[copy] = contentRefs[original] and table.clone(contentRefs[original])
		local copies = copy:GetDescendants()
		for i, child in original:GetDescendants() do
			if contentRefs[child] then
				contentRefs[copies[i]] = table.clone(contentRefs[child])
			end
		end
	end
	function host.deviceWrite(o, k, v)
		local name = contentNames[k] or k
		if contentRefs[o] then
			contentRefs[o][name] = nil
		end
		if typeof(v) == "Content" and v.SourceType == Enum.ContentSourceType.Object then
			if not host.isRemoved(o) then
				contentRefs[o] = contentRefs[o] or {}
				contentRefs[o][name] = v
			end
			return true
		end
		if (k == "WorldPosition" or k == "WorldCFrame" or k == "Position") and o:IsA("Attachment") then
			local base, current = attachmentBase(o), attachmentLocal(o)
			if k == "Position" then
				o.CFrame = CFrame.new(v) * current.Rotation
			elseif k == "WorldCFrame" then
				o.CFrame = base:ToObjectSpace(v)
			else
				o.CFrame = base:ToObjectSpace(CFrame.new(v) * (base * current).Rotation)
			end
			return true
		end
		if device[k] ~= nil and o.ClassName == "UserInputService" then
			if not host.isRemoved(o) then
				overrides[o] = overrides[o] or {}
				overrides[o][k] = v
			end
			return true
		end
	end
	function host.default(obj, k)
		if k == "GamepadCursorEnabled" and obj.ClassName == "GamepadService" then
			return false
		end
		if k == "LocaleId" and obj.ClassName == "Player" then
			return "en-us"
		end
		if k == "PreferredTransparency" and obj.ClassName == "GuiService" then
			return 1
		end
		if k == "TopbarInset" and obj.ClassName == "GuiService" then
			return Rect.new(0, 0, ui.viewport().X, ui.inset().Y)
		end
		local ref = contentRefs[obj] and contentRefs[obj][if k == "TextureContent" then "ColorMapContent" else k]
		if ref then
			return ref
		end
		if (k == "WorldPosition" or k == "WorldCFrame" or k == "Position") and obj:IsA("Attachment") then
			local current = attachmentLocal(obj)
			if k == "Position" then
				return current.Position
			end
			local world = attachmentBase(obj) * current
			return if k == "WorldCFrame" then world else world.Position
		end
		if overrides[obj] and overrides[obj][k] ~= nil then
			return overrides[obj][k]
		end
		if k == "MenuIsOpen" and obj.ClassName == "GuiService" then
			return false
		end
		if k == "Occupant" and (obj.ClassName == "Seat" or obj.ClassName == "VehicleSeat") then
			return host.seated[obj]
		end
		if k == "MoveDirection" and obj.ClassName == "Humanoid" then
			return Vector3.zero
		end
		if k == "FloorMaterial" and obj.ClassName == "Humanoid" then
			return Enum.Material.Air
		end
		if k == "TimeLength" and obj.ClassName == "Sound" then
			local seconds = (headless.soundLengths or {})[obj.SoundId]
			if not seconds then
				host.limit("missingSoundLength")
			end
			return seconds or 0
		end
		if k == "IsPlaying" and obj.ClassName == "AudioPlayer" then
			return audioPlaying[obj] == true
		end
		if k == "IsPlaying" and obj.ClassName == "Sound" then
			return obj.Playing
		end
		if (k == "AssemblyMass" or k == "Mass") and obj:IsA("BasePart") then
			host.limit("estimatedMass")
			return obj.Size.X * obj.Size.Y * obj.Size.Z * 0.7
		end
		if k == "AssemblyCenterOfMass" and obj:IsA("BasePart") then
			host.limit("estimatedMass")
			return obj.Position
		end
		if k == "ViewportSize" and obj.ClassName == "Camera" then
			return ui.viewport()
		end
		if k == "AbsoluteContentSize" and (obj:IsA("UIListLayout") or obj:IsA("UIGridLayout")) then
			host.limit("approximateLayout")
			return ui.box(obj).size
		end
		if k == "TextBounds" and ui.isText(obj) then
			host.limit("estimatedText")
			return ui.textBounds(obj)
		end
		if (k == "AbsoluteSize" or k == "AbsolutePosition") and obj:IsA("GuiBase2d") then
			host.limit("approximateLayout")
			local box = ui.box(obj)
			return if k == "AbsoluteSize" then box.size else box.pos
		end
		if k == "RequestQueueSize" and obj.ClassName == "ContentProvider" then
			return 0
		end
		if k == "CreatorType" and obj.ClassName == "DataModel" then
			return headless.creatorType or Enum.CreatorType.User
		end
		if k == "CreatorId" and obj.ClassName == "DataModel" then
			return headless.creatorId or 0
		end
		if device[k] ~= nil and obj.ClassName == "UserInputService" then
			return device[k]
		end
	end
	method("PolicyService", "GetPolicyInfoForPlayerAsync", function(_, p)
		local policy = (headless.policies or {})[p.UserId]
		if not policy then
			host.limit("missingPolicy")
			error("No policy fixture for user " .. p.UserId, 2)
		end
		return table.clone(policy)
	end)
	local lastInput = host.instanceTable()
	method("UserInputService", "GetLastInputType", function(service)
		return lastInput[service] or Enum.UserInputType.Keyboard
	end)
	method("UserInputService", "GetFocusedTextBox", function(s)
		return s:FindFirstChild("FocusedTextBox")
	end)
	local function product(_, id, kind)
		local products = headless.products or {}
		local value = products[id]
		if not value then
			host.limit("missingProduct")
			error("Missing product fixture " .. tostring(id), 2)
		end
		return table.clone(value)
	end
	method("MarketplaceService", "GetProductInfo", product)
	method("MarketplaceService", "GetProductInfoAsync", product)
	local pressed = host.instanceTable()
	method("UserInputService", "IsKeyDown", function(s, key)
		return (pressed[s] or {})[key] == true
	end)
	method("Player", "GetMouse", function(p)
		local mouse = p:FindFirstChildOfClass("PlayerMouse") or Instance.new("PlayerMouse")
		mouse.Parent = p
		return mouse
	end)
	function headless.prompt(player, prompt)
		assert(
			player.Parent == game.Players
				and prompt:IsA("ProximityPrompt")
				and prompt.Enabled
				and prompt:IsDescendantOf(env.workspace),
			"Invalid interaction"
		)
		local source = prompt.Parent
		local pos = if source:IsA("Attachment") then source.WorldPosition else source:GetPivot().Position
		assert(player.Character and player:DistanceFromCharacter(pos) <= prompt.MaxActivationDistance, "Out of range")
		prompt.Triggered:fire(player)
		game:GetService("ProximityPromptService").PromptTriggered:fire(prompt, player)
	end
	local fetchStatus = {}
	method("ContentProvider", "GetAssetFetchStatus", function(_, id)
		return if (headless.preloaded or {})[id] then Enum.AssetFetchStatus.Success else fetchStatus[id] or Enum.AssetFetchStatus.None
	end)
	method("ContentProvider", "PreloadAsync", function(_, objects, callback)
		for _, item in objects do
			local id = tostring(item)
			local ready = (headless.preloaded or {})[id]
			if not ready then
				host.limit("unavailableContent")
			end
			fetchStatus[id] = if ready then Enum.AssetFetchStatus.Success else Enum.AssetFetchStatus.Failure
			if callback then
				callback(id, fetchStatus[id])
			end
		end
	end)
	local function bounds(model)
		local rotation = if model.PrimaryPart then model.PrimaryPart.CFrame.Rotation else CFrame.identity
		local lo, hi
		for _, part in model:GetDescendants() do
			if part:IsA("BasePart") then
				local cf = rotation:ToObjectSpace(part.CFrame)
				local size = part.Size
				local r = (cf.RightVector:Abs() * size.X + cf.UpVector:Abs() * size.Y + cf.LookVector:Abs() * size.Z)
					/ 2
				local a, b = cf.Position - r, cf.Position + r
				lo = if lo then lo:Min(a) else a
				hi = if hi then hi:Max(b) else b
			end
		end
		if not lo then
			return model:GetPivot(), Vector3.zero
		end
		return rotation * CFrame.new((lo + hi) / 2), hi - lo
	end
	method("Model", "GetBoundingBox", bounds)
	method("Model", "GetExtentsSize", function(m)
		local _, size = bounds(m)
		return size
	end)
	method("Model", "SetPrimaryPartCFrame", function(m, cf)
		assert(m.PrimaryPart, "Missing PrimaryPart")
		m:PivotTo(cf)
	end)
	method("Model", "GetPrimaryPartCFrame", function(m)
		return m.PrimaryPart.CFrame
	end)
	method("GuiService", "IsTenFootInterface", function()
		return false
	end)
	local actions = host.instanceTable()
	local order = 0
	local function bind(s, name, fn, touch, priority, ...)
		if host.isRemoved(s) then
			return
		end
		actions[s] = actions[s] or {}
		order += 1
		actions[s][name] = { name = name, fn = fn, keys = { ... }, priority = priority, order = order }
	end
	method("ContextActionService", "BindActionAtPriority", bind)
	method("ContextActionService", "BindAction", function(s, name, fn, touch, ...)
		bind(s, name, fn, touch, 2000, ...)
	end)
	method("ContextActionService", "UnbindAction", function(s, name)
		if actions[s] then
			actions[s][name] = nil
		end
	end)
	local function actionState(action)
		local kind = action.Type
		local held = 0
		local x, y = 0, 0
		local world = action:FindFirstAncestorOfClass("DataModel")
		local context = action.Parent
		if world and action.Enabled and context and context:IsA("InputContext") and context.Enabled then
			local keys = pressed[world:GetService("UserInputService")] or {}
			local function on(key)
				return if key ~= Enum.KeyCode.None and keys[key] then 1 else 0
			end
			for _, binding in action:GetChildren() do
				if binding:IsA("InputBinding") then
					local scale = binding.Scale
					held += on(binding.KeyCode) * scale
					local move = Vector2.new(on(binding.Right) - on(binding.Left), on(binding.Up) - on(binding.Down))
					if binding.ClampMagnitudeToOne and move.Magnitude > 1 then
						move = move.Unit
					end
					x += move.X * scale
					y += move.Y * scale
				end
			end
		end
		if kind == Enum.InputActionType.Bool then
			return held ~= 0
		elseif kind == Enum.InputActionType.Direction1D then
			return math.clamp(held + y, -1, 1)
		elseif kind == Enum.InputActionType.Direction2D then
			return Vector2.new(x, y)
		end
		error(`{kind} is not simulated`, 3)
	end
	method("InputAction", "GetState", actionState)
	for _, key in { "Pressed", "Released", "StateChanged" } do
		property("InputAction", key, function(action)
			return host.event(action, key)
		end)
	end
	local function stateKey(v)
		return if typeof(v) == "Vector2" then `{v.X},{v.Y}` else tostring(v)
	end
	local function dispatchInput(world, service, data, processed)
		local kind = data.UserInputType
		if service:GetLastInputType() ~= kind then
			lastInput[service] = kind
			service.LastInputTypeChanged:fire(kind)
		end
		if processed then
			return true
		end
		local cas = world:GetService("ContextActionService")
		local list = {}
		for _, action in actions[cas] or {} do
			if
				table.find(action.keys, kind)
				or (kind == Enum.UserInputType.Keyboard and table.find(action.keys, data.KeyCode))
			then
				table.insert(list, action)
			end
		end
		table.sort(list, function(a, b)
			if a.priority ~= b.priority then
				return a.priority > b.priority
			end
			return a.order > b.order
		end)
		for _, action in list do
			if action.fn(action.name, data.UserInputState, data) ~= Enum.ContextActionResult.Pass then
				return true
			end
		end
		return false
	end
	host.pointer(host, headless, ui, dispatchInput)
	function headless.key(player, key, down)
		local world = headless.clientGame(player)
		local input = world:GetService("UserInputService")
		local before = {}
		for _, action in world:GetDescendants() do
			if action:IsA("InputAction") then
				local ok, state = pcall(actionState, action)
				if ok then
					table.insert(before, { action = action, state = state })
				end
			end
		end
		pressed[input] = pressed[input] or {}
		pressed[input][key] = down
		host.onClient(player, function()
			for _, entry in before do
				local action = entry.action
				-- A handler may have removed this action or a later one.
				if not action.Parent then
					continue
				end
				local state = actionState(action)
				if stateKey(state) ~= stateKey(entry.state) then
					if action.Type == Enum.InputActionType.Bool then
						(if state then action.Pressed else action.Released):fire()
					end
					if action.Parent then
						action.StateChanged:fire(state)
					end
				end
			end
		end)
		local state = if down then Enum.UserInputState.Begin else Enum.UserInputState.End
		local data = {
			KeyCode = key,
			UserInputType = Enum.UserInputType.Keyboard,
			UserInputState = state,
			Position = Vector3.zero,
			Delta = Vector3.zero,
		}
		host.onClient(player, function()
			local sink = dispatchInput(world, input, data, false)
			local e = if down then input.InputBegan else input.InputEnded
			e:fire(data, sink)
		end)
	end
	local ui = host.instanceTable()
	method("StarterGui", "SetCore", function(s, key, data)
		if host.isRemoved(s) then
			return
		end
		ui[s] = ui[s] or {}
		ui[s][key] = data
	end)
	method("StarterGui", "GetCore", function(s, key)
		return (ui[s] or {})[key]
	end)
	method("TextBox", "IsFocused", function(s)
		return s:GetAttribute("Focused") == true
	end)
	method("TextService", "GetTextSize", function(_, str, height, font, limit)
		host.limit("estimatedText")
		local w = (utf8.len(str) or #str) * height * 0.55
		return Vector2.new(math.min(limit.X, w), math.max(1, math.ceil(w / math.max(1, limit.X))) * height)
	end)
	method("TeleportService", "SetTeleportGui", function(s, gui)
		if host.isRemoved(s) then
			return
		end
		ui[s] = gui
	end)
	method("Workspace", "BulkMoveTo", function(_, parts, frames)
		assert(#parts == #frames, "Different part and transform counts")
		for i, part in parts do
			part.CFrame = frames[i]
		end
	end)
	method("ParticleEmitter", "Emit", function(_, n)
		headless.emitted = (headless.emitted or 0) + (n or 16)
	end)
	local function project(cam, point)
		local view = cam.ViewportSize
		local pos = cam.CFrame:PointToObjectSpace(point)
		local z = -pos.Z
		local scale = view.Y / (2 * math.tan(math.rad(cam.FieldOfView / 2)) * z)
		local x, y = view.X / 2 + pos.X * scale, view.Y / 2 - pos.Y * scale
		return Vector3.new(x, y, z), z > 0 and x >= 0 and y >= 0 and x <= view.X and y <= view.Y
	end
	local function unproject(cam, x, y, depth)
		local v = cam.ViewportSize
		local f = v.Y / (2 * math.tan(math.rad(cam.FieldOfView / 2)))
		local d = cam.CFrame:VectorToWorldSpace(Vector3.new(x - v.X / 2, v.Y / 2 - y, -f)).Unit
		return Ray.new(cam.CFrame.Position + d * (depth or 0), d)
	end
	method("Camera", "WorldToViewportPoint", project)
	method("Camera", "WorldToScreenPoint", function(cam, point)
		local p, visible = project(cam, point)
		local inset = host.ui.inset()
		return p - Vector3.new(inset.X, inset.Y, 0), visible
	end)
	method("Camera", "ScreenPointToRay", function(cam, x, y, depth)
		local inset = host.ui.inset()
		return unproject(cam, x + inset.X, y + inset.Y, depth)
	end)
	method("Camera", "ViewportPointToRay", unproject)
	local seated = host.instanceTable()
	for _, class in { "Seat", "VehicleSeat" } do
		method(class, "Sit", function(seat, h)
			if host.isRemoved(seat) then
				return
			end
			local old = seated[seat]
			if old then
				old.Sit = false
				old.Seated:fire(false, nil)
			end
			seated[seat] = h
			h.Sit = true
			h.Seated:fire(true, seat)
		end)
	end
	host.seated = seated
	method("EncodingService", "Base64Encode", function(_, input)
		return host.base64Encode(input)
	end)
	method("EncodingService", "Base64Decode", function(_, input)
		return host.base64Decode(input)
	end)
	method("EncodingService", "DecompressBuffer", function(_, input, algorithm)
		if algorithm ~= Enum.CompressionAlgorithm.Zstd then
			error("Only Zstd decompression is simulated", 2)
		end
		return host.zstdDecompress(input)
	end)
	local function extent(v, name, low, high)
		if typeof(v) ~= "Vector2" or v.X % 1 ~= 0 or v.Y % 1 ~= 0 or v.X < low or v.Y < low or v.X > high or v.Y > high then
			error(`{name} must be a Vector2 of whole numbers from {low} to {high}`, 3)
		end
		return v.X, v.Y
	end
	local function region(image, position, size)
		local state = images[image] or error("EditableImage was destroyed", 3)
		local x, y = extent(position, "Position", 0, 1023)
		local w, h = extent(size, "Size", 1, 1024)
		if x + w > state.width or y + h > state.height then
			error("Region is outside the EditableImage", 3)
		end
		return state, x, y, w, h
	end
	method("AssetService", "CreateEditableImage", function(_, options)
		local width, height = extent(options and options.Size or Vector2.new(512, 512), "Size", 1, 1024)
		local image = Instance.new("EditableImage")
		image.Size = Vector2.new(width, height)
		images[image] = { width = width, height = height, pixels = buffer.create(width * height * 4), version = 0 }
		return image
	end)
	method("EditableImage", "WritePixelsBuffer", function(image, position, size, input)
		local state, x, y, w, h = region(image, position, size)
		if typeof(input) ~= "buffer" or buffer.len(input) ~= w * h * 4 then
			error("Buffer length must be Size.X * Size.Y * 4", 2)
		end
		for row = 0, h - 1 do
			buffer.copy(state.pixels, ((y + row) * state.width + x) * 4, input, row * w * 4, w * 4)
		end
		state.version += 1
	end)
	method("EditableImage", "ReadPixelsBuffer", function(image, position, size)
		local state, x, y, w, h = region(image, position, size)
		local out = buffer.create(w * h * 4)
		for row = 0, h - 1 do
			buffer.copy(out, row * w * 4, state.pixels, ((y + row) * state.width + x) * 4, w * 4)
		end
		return out
	end)
	host.images = images
end
