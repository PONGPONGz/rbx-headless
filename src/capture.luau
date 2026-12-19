-- Loaded only on request. Sample the scene just before the scheduler moves
-- to the next virtual instant, after all work at the current time has run.
return function(host, emit, fps, still, makeCanvas)
	local start, frames = host.clock(), 0
	local ids, serial = {}, 0
	local imageIds, imageSerial, sent = setmetatable({}, { __mode = "k" }), 0, setmetatable({}, { __mode = "k" })
	local function position(p)
		return p.Position
	end
	local function components(cf)
		return { cf:GetComponents() }
	end
	local function rgb(c)
		return { c.R, c.G, c.B }
	end
	-- Pixels cross into the renderer once per image version, as base64.
	local function imageOf(content, images)
		local ok, object = pcall(function()
			return content.SourceType == Enum.ContentSourceType.Object and content.Object
		end)
		local state = ok and object and host.images and host.images[object]
		if not state then
			return nil
		end
		if not imageIds[object] then
			imageSerial += 1
			imageIds[object] = imageSerial
		end
		local id = imageIds[object]
		if sent[object] ~= state.version then
			sent[object] = state.version
			table.insert(images, {
				id = id,
				width = state.width,
				height = state.height,
				data = buffer.tostring(host.base64Encode(state.pixels)),
			})
		end
		return id
	end
	local captureCanvas = makeCanvas(host, imageOf, rgb)
	local function surfaces(p, images, panels)
		local list = {}
		for _, child in p:GetChildren() do
			local isTexture = child:IsA("Texture")
			if not (isTexture or child:IsA("Decal")) or child.Transparency >= 1 then
				continue
			end
			local ok, content = pcall(function()
				return child.ColorMapContent
			end)
			local image = ok and imageOf(content, images)
			if image then
				table.insert(list, {
					face = child.Face.Name,
					image = image,
					color = rgb(child.Color3),
					opacity = 1 - child.Transparency,
					tile = if isTexture
						then { child.StudsPerTileU, child.StudsPerTileV, child.OffsetStudsU, child.OffsetStudsV }
						else nil,
				})
			end
		end
		for _, gui in panels[p] or {} do
			local canvas = captureCanvas(gui, images)
			if canvas then
				table.insert(list, { face = gui.Face.Name, canvas = canvas, color = { 1, 1, 1 }, opacity = 1 })
			end
		end
		return if #list > 0 then list else nil
	end
	-- Each rect is { xScale, xOffset, yScale, yOffset, wScale, wOffset, hScale, hOffset }
	-- of the billboard canvas, resolved to pixels by the renderer.
	local function layout(parent, gui)
		local p, s, a = gui.Position, gui.Size, gui.AnchorPoint
		local ws, wo = parent[5] * s.X.Scale, parent[6] * s.X.Scale + s.X.Offset
		local hs, ho = parent[7] * s.Y.Scale, parent[8] * s.Y.Scale + s.Y.Offset
		return {
			parent[1] + parent[5] * p.X.Scale - a.X * ws,
			parent[2] + parent[6] * p.X.Scale + p.X.Offset - a.X * wo,
			parent[3] + parent[7] * p.Y.Scale - a.Y * hs,
			parent[4] + parent[8] * p.Y.Scale + p.Y.Offset - a.Y * ho,
			ws,
			wo,
			hs,
			ho,
		}
	end
	local function paint(parent, rect, items, images)
		local children = {}
		for i, child in parent:GetChildren() do
			if child:IsA("GuiObject") and child.Visible then
				table.insert(children, { child = child, order = i })
			end
		end
		table.sort(children, function(a, b)
			if a.child.ZIndex ~= b.child.ZIndex then
				return a.child.ZIndex < b.child.ZIndex
			end
			return a.order < b.order
		end)
		for _, entry in children do
			local gui = entry.child
			local box = layout(rect, gui)
			if gui.BackgroundTransparency < 1 then
				table.insert(items, {
					rect = box,
					color = rgb(gui.BackgroundColor3),
					opacity = 1 - gui.BackgroundTransparency,
					rotation = gui.Rotation,
				})
			end
			if (gui:IsA("ImageLabel") or gui:IsA("ImageButton")) and gui.ImageTransparency < 1 then
				local image = imageOf(gui.ImageContent, images)
				if image then
					local offset, size = gui.ImageRectOffset, gui.ImageRectSize
					table.insert(items, {
						rect = box,
						color = rgb(gui.ImageColor3),
						opacity = 1 - gui.ImageTransparency,
						rotation = gui.Rotation,
						image = image,
						source = { offset.X, offset.Y, size.X, size.Y },
					})
				end
			end
			paint(gui, box, items, images)
		end
	end
	local function anchorOf(gui, world)
		local adornee = gui.Adornee or gui.Parent
		local ok, present = pcall(function()
			return adornee:IsDescendantOf(world)
		end)
		if not (ok and present) then
			return nil
		end
		if adornee:IsA("Attachment") then
			return adornee.WorldPosition
		elseif adornee:IsA("BasePart") then
			local ok, pos = pcall(position, adornee)
			return if ok and pos then pos else adornee.CFrame.Position
		elseif adornee:IsA("Model") then
			return adornee:GetPivot().Position
		end
		return nil
	end
	local function billboard(gui, world, images)
		if not gui.Enabled then
			return nil
		end
		local anchor = anchorOf(gui, world)
		if not anchor then
			return nil
		end
		local items = {}
		paint(gui, { 0, 0, 0, 0, 1, 0, 1, 0 }, items, images)
		if #items == 0 then
			return nil
		end
		local size, offset, world = gui.Size, gui.StudsOffset, gui.StudsOffsetWorldSpace
		return {
			anchor = { anchor.X + world.X, anchor.Y + world.Y, anchor.Z + world.Z },
			offset = { offset.X, offset.Y, offset.Z },
			size = { size.X.Scale, size.X.Offset, size.Y.Scale, size.Y.Offset },
			top = gui.AlwaysOnTop,
			items = items,
		}
	end
	local function snapshot(final)
		local root, isClient = host.captureTarget(final)
		local world = root:GetService("Workspace")
		local parts, boards, images = {}, {}, {}
		local panels = {}
		local function scan(container)
			for _, gui in container:GetDescendants() do
				if gui:IsA("BillboardGui") then
					assert(#boards < 10000, "Capture exceeds 10000 billboards")
					table.insert(boards, billboard(gui, world, images))
				elseif gui:IsA("SurfaceGui") and gui.Enabled then
					local part = gui.Adornee or gui.Parent
					if part and part:IsA("BasePart") then
						panels[part] = panels[part] or {}
						table.insert(panels[part], gui)
					end
				end
			end
		end
		scan(world)
		local player = isClient and root:GetService("Players").LocalPlayer
		if player then
			for _, child in player:GetChildren() do
				if child:IsA("PlayerGui") then
					scan(child)
				end
			end
		end
		for _, p in world:GetDescendants() do
			if not p:IsA("BasePart") or p:IsA("Terrain") then
				continue
			end
			local decals = surfaces(p, images, panels)
			if p.Transparency >= 1 and not decals then
				continue
			end
			assert(#parts < 10000, "Capture exceeds 10000 visible parts")
			local cf, size, color = p.CFrame, p.Size, p.Color
			-- Lune stores an explicit Position separately from CFrame.
			local ok, pos = pcall(position, p)
			if ok and pos then
				cf = CFrame.new(pos) * cf.Rotation
			end
			local key = p:GetDebugId()
			if not ids[key] then
				serial += 1
				ids[key] = serial
			end
			local shape = "Block"
			if p:IsA("Part") then
				shape = p.Shape.Name
			elseif p:IsA("WedgePart") then
				shape = "Wedge"
			end
			table.insert(parts, {
				id = ids[key],
				name = p.Name,
				shape = shape,
				transform = components(cf),
				size = { size.X, size.Y, size.Z },
				color = { color.R, color.G, color.B },
				opacity = 1 - math.clamp(p.Transparency, 0, 1),
				decals = decals,
			})
		end
		local view, players, messages, datastore = host.view()
		local center = view and view.center
		local camera = isClient and world.CurrentCamera
		return {
			parts = parts,
			screen = if player then captureCanvas(player, images) else nil,
			billboards = if #boards > 0 then boards else nil,
			images = if #images > 0 then images else nil,
			perspective = if camera and not view
				then { transform = components(camera.CFrame), fov = camera.FieldOfView }
				else nil,
			time = host.clock(),
			players = players,
			messages = messages,
			datastore = datastore,
			center = center and { center.X, center.Y, center.Z },
			height = view and view.height,
			yaw = view and view.yaw,
			pitch = view and view.pitch,
		}
	end
	host.setSampler(if still
		then nil
		else function(to)
			local due = math.ceil((to - start) * fps - 1e-7)
			if due > frames then
				emit(snapshot(), due - frames)
				frames = due
			end
		end)
	return function()
		host.setSampler(nil)
		-- Preserve the final pose even for zero-duration checks and assertions.
		emit(snapshot(true), 1)
	end
end
